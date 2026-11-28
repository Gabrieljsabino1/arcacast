//! WASAPI Process Loopback: captura o áudio de uma árvore de processos (Win10 2004+).

use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use windows::core::{implement, Interface, Ref, HRESULT, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::BLOB;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject,
};
use windows::Win32::System::Variant::VT_BLOB;

use super::mixer::{SourceBuffer, CHANNELS, SAMPLE_RATE};
use crate::com::ComGuard;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopbackMode {
    /// Só o áudio da árvore do processo alvo.
    Include,
    /// Todo o áudio do sistema, exceto a árvore do processo alvo.
    Exclude,
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct ActivationHandler {
    done: Mutex<Option<mpsc::SyncSender<()>>>,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for ActivationHandler_Impl {
    fn ActivateCompleted(&self, _op: Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        if let Some(tx) = self.done.lock().unwrap().take() {
            let _ = tx.send(());
        }
        Ok(())
    }
}

/// Uma captura em andamento. Para quando é dropada.
pub struct ProcessLoopback {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub pid: u32,
    pub mode: LoopbackMode,
}

impl ProcessLoopback {
    /// Inicia a captura do processo `pid` (e filhos) escrevendo em `sink`.
    /// Retorna só depois que o cliente de áudio foi ativado e iniciado.
    pub fn start(pid: u32, mode: LoopbackMode, sink: Arc<SourceBuffer>) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name(format!("arca-audio-{pid}"))
            .spawn(move || {
                let _com = ComGuard::mta();
                match open_client(pid, mode) {
                    Ok((client, capture, event)) => {
                        let _ = ready_tx.send(Ok(()));
                        if let Err(e) = capture_loop(&capture, event, &stop2, &sink) {
                            tracing::warn!(pid, "captura de áudio encerrada: {e:#}");
                        }
                        unsafe {
                            let _ = client.Stop();
                            let _ = CloseHandle(event);
                        }
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })?;
        ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| anyhow!("timeout ativando process loopback"))??;
        Ok(Self { stop, thread: Some(thread), pid, mode })
    }
}

impl Drop for ProcessLoopback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn capture_format() -> WAVEFORMATEX {
    let block_align = CHANNELS as u16 * 4;
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
        nChannels: CHANNELS as u16,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * block_align as u32,
        nBlockAlign: block_align,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

fn open_client(pid: u32, mode: LoopbackMode) -> Result<(IAudioClient, IAudioCaptureClient, HANDLE)> {
    unsafe {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: match mode {
                        LoopbackMode::Include => PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                        LoopbackMode::Exclude => PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
                    },
                },
            },
        };
        // O PROPVARIANT só aponta para `params`; não pode passar por PropVariantClear.
        let mut pv: ManuallyDrop<PROPVARIANT> = ManuallyDrop::new(PROPVARIANT::default());
        {
            let inner = &mut *pv.Anonymous.Anonymous;
            inner.vt = VT_BLOB;
            inner.Anonymous.blob = BLOB {
                cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                pBlobData: &mut params as *mut _ as *mut u8,
            };
        }

        let (tx, rx) = mpsc::sync_channel(1);
        let handler: IActivateAudioInterfaceCompletionHandler =
            ActivationHandler { done: Mutex::new(Some(tx)) }.into();
        let op = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*pv as *const PROPVARIANT),
            &handler,
        )
        .context("ActivateAudioInterfaceAsync")?;
        rx.recv_timeout(Duration::from_secs(5)).map_err(|_| anyhow!("ativação não completou"))?;

        let mut hr = HRESULT(0);
        let mut unk = None;
        op.GetActivateResult(&mut hr, &mut unk)?;
        hr.ok().context("process loopback recusado (Windows 10 2004+ necessário)")?;
        let client: IAudioClient = unk.ok_or_else(|| anyhow!("sem interface ativada"))?.cast()?;

        let fmt = capture_format();
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK
                    | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                200_000, // 20 ms em unidades de 100 ns
                0,
                &fmt,
                None,
            )
            .context("IAudioClient::Initialize")?;
        let capture: IAudioCaptureClient = client.GetService()?;
        let event = CreateEventW(None, false, false, PCWSTR::null())?;
        client.SetEventHandle(event)?;
        client.Start()?;
        Ok((client, capture, event))
    }
}

fn capture_loop(capture: &IAudioCaptureClient, event: HANDLE, stop: &AtomicBool, sink: &SourceBuffer) -> Result<()> {
    let mut task_index = 0u32;
    let mmcss = unsafe { AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut task_index) };
    let result = (|| -> Result<()> {
        while !stop.load(Ordering::Relaxed) {
            if unsafe { WaitForSingleObject(event, 100) } != WAIT_OBJECT_0 {
                continue;
            }
            loop {
                let next = unsafe { capture.GetNextPacketSize()? };
                if next == 0 {
                    break;
                }
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                unsafe { capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)? };
                let samples = frames as usize * CHANNELS;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    sink.push_silence(samples);
                } else {
                    let slice = unsafe { std::slice::from_raw_parts(data as *const f32, samples) };
                    sink.push(slice);
                }
                unsafe { capture.ReleaseBuffer(frames)? };
            }
        }
        Ok(())
    })();
    if let Ok(h) = mmcss {
        unsafe {
            let _ = AvRevertMmThreadCharacteristics(h);
        }
    }
    result
}
