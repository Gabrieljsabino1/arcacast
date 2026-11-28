//! Reprodução no dispositivo de saída padrão (WASAPI compartilhado, orientado a evento).
//! Reabre automaticamente se o usuário trocar o fone/saída padrão ou desconectar um dispositivo USB/Bluetooth.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject,
};

use super::mixer::{SourceBuffer, CHANNELS, SAMPLE_RATE};
use crate::com::ComGuard;

/// Toca continuamente o conteúdo de um `SourceBuffer` (silêncio quando vazio), acompanhando trocas de saída padrão.
pub struct AudioPlayer {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AudioPlayer {
    pub fn start(source: Arc<SourceBuffer>) -> Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);
        let thread = std::thread::Builder::new().name("arca-audio-out".into()).spawn(move || {
            let _com = ComGuard::mta();
            supervisor_loop(&source, &stop2, ready_tx);
        })?;
        ready_rx.recv_timeout(Duration::from_secs(5)).map_err(|_| anyhow!("timeout abrindo saída de áudio"))??;
        Ok(Self { stop, thread: Some(thread) })
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

unsafe fn device_id(dev: &IMMDevice) -> Option<String> {
    let raw = dev.GetId().ok()?;
    let s = raw.to_string().ok();
    CoTaskMemFree(Some(raw.0 as *const _));
    s
}

fn supervisor_loop(source: &SourceBuffer, stop: &AtomicBool, ready: mpsc::SyncSender<Result<()>>) {
    let enumerator: IMMDeviceEnumerator = match unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
        Ok(e) => e,
        Err(e) => {
            let _ = ready.send(Err(anyhow!("{e:#}")));
            return;
        }
    };
    let mut ready = Some(ready);
    let mut idx = 0u32;
    let mmcss = unsafe { AvSetMmThreadCharacteristicsW(windows::core::w!("Pro Audio"), &mut idx) };

    while !stop.load(Ordering::Relaxed) {
        match unsafe { run_endpoint(&enumerator, source, stop, &mut ready) } {
            Ok(()) => {}
            Err(e) => {
                if let Some(tx) = ready.take() {
                    // Mesmo sem saída ativa no momento da abertura, libera o espectador para assistir vídeo
                    // e segue tentando reconectar o áudio em background.
                    tracing::warn!("saída de áudio indisponível no início ({e:#}), aguardando dispositivo...");
                    let _ = tx.send(Ok(()));
                } else {
                    tracing::debug!("trocando/reabrindo saída de áudio: {e:#}");
                }
                // Evita spin se não houver dispositivo de som conectado.
                for _ in 0..4 {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }

    if let Ok(h) = mmcss {
        unsafe {
            let _ = AvRevertMmThreadCharacteristics(h);
        }
    }
}

unsafe fn run_endpoint(
    enumerator: &IMMDeviceEnumerator,
    source: &SourceBuffer,
    stop: &AtomicBool,
    ready: &mut Option<mpsc::SyncSender<Result<()>>>,
) -> Result<()> {
    let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).context("sem saída de áudio")?;
    let active_id = device_id(&device);
    let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
    let block_align = CHANNELS as u16 * 4;
    let fmt = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
        nChannels: CHANNELS as u16,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * block_align as u32,
        nBlockAlign: block_align,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
        300_000, // 30 ms de buffer no dispositivo
        0,
        &fmt,
        None,
    )?;
    let event = CreateEventW(None, false, false, None)?;
    if let Err(e) = client.SetEventHandle(event) {
        let _ = CloseHandle(event);
        return Err(e.into());
    }
    let render: IAudioRenderClient = match client.GetService() {
        Ok(r) => r,
        Err(e) => {
            let _ = CloseHandle(event);
            return Err(e.into());
        }
    };
    let buffer_frames = client.GetBufferSize()?;
    client.Start()?;
    if let Some(tx) = ready.take() {
        let _ = tx.send(Ok(()));
    }

    let mut scratch = vec![0.0f32; buffer_frames as usize * CHANNELS];
    let mut last_dev_check = Instant::now();
    let result = (|| -> Result<()> {
        while !stop.load(Ordering::Relaxed) {
            if last_dev_check.elapsed() >= Duration::from_millis(1500) {
                last_dev_check = Instant::now();
                if let Ok(cur) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                    if device_id(&cur) != active_id {
                        // O usuário trocou o dispositivo padrão (ex.: caixa de som -> fone Bluetooth).
                        return Ok(());
                    }
                }
            }
            if WaitForSingleObject(event, 100) != WAIT_OBJECT_0 {
                continue;
            }
            let padding = client.GetCurrentPadding()?;
            let frames = buffer_frames - padding;
            if frames == 0 {
                continue;
            }
            let samples = frames as usize * CHANNELS;
            scratch[..samples].fill(0.0);
            source.read_into(&mut scratch[..samples]);
            let ptr = render.GetBuffer(frames)? as *mut f32;
            std::ptr::copy_nonoverlapping(scratch.as_ptr(), ptr, samples);
            render.ReleaseBuffer(frames, 0)?;
        }
        Ok(())
    })();

    let _ = client.Stop();
    let _ = CloseHandle(event);
    result
}
