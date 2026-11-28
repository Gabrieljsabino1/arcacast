//! Enumeração das sessões de áudio ativas, agrupadas por aplicativo (processo raiz).

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use windows::core::Interface;
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

use crate::com::ComGuard;
use crate::process::{friendly_name, ProcessTable};

/// Um aplicativo que tem sessão de áudio em algum dispositivo de saída.
#[derive(Debug, Clone)]
pub struct AudioApp {
    /// PID raiz da árvore (alvo do process loopback).
    pub root_pid: u32,
    pub exe: String,
    pub name: String,
    /// PIDs das sessões encontradas (podem ser processos filhos).
    pub session_pids: Vec<u32>,
    /// Alguma sessão está tocando agora.
    pub active: bool,
    /// Maior pico instantâneo (0.0..=1.0) entre as sessões.
    pub peak: f32,
}

/// Apps com janela aberta (raiz da árvore de processos + executável), em cache por 2,5 s.
fn windowed_apps() -> Vec<(u32, String)> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Vec<(u32, String)>)>>> = OnceLock::new();
    let m = CACHE.get_or_init(|| Mutex::new(None));
    if let Some((t, v)) = &*m.lock().unwrap() {
        if t.elapsed() < Duration::from_millis(2500) {
            return v.clone();
        }
    }
    let mut v: Vec<(u32, String)> = crate::video::list_windows()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|t| match t {
            crate::video::CaptureTarget::Window { app_root_pid, exe, .. } => Some((app_root_pid, exe)),
            _ => None,
        })
        .filter(|(_, exe)| !IGNORED_WINDOW_EXES.iter().any(|x| exe.eq_ignore_ascii_case(x)))
        .collect();
    v.sort();
    v.dedup();
    *m.lock().unwrap() = Some((Instant::now(), v.clone()));
    v
}

/// Janelas do sistema que nunca tocam o som que alguém quer transmitir.
const IGNORED_WINDOW_EXES: &[&str] = &[
    "explorer.exe",
    "ApplicationFrameHost.exe",
    "TextInputHost.exe",
    "SystemSettings.exe",
    "ShellExperienceHost.exe",
    "StartMenuExperienceHost.exe",
    "SearchHost.exe",
    "LockApp.exe",
];

/// Lista os apps que podem ter o áudio transmitido: os que têm sessão de áudio em algum dispositivo de
/// saída **e** os que só têm uma janela aberta. O process loopback funciona mesmo antes de o app tocar
/// algo, então o usuário pode escolher o Chrome ou o jogo com o som parado e ele entra quando tocar.
pub fn list_audio_apps() -> Result<Vec<AudioApp>> {
    let _com = ComGuard::mta();
    let mut procs = ProcessTable::cached()?;
    let own_pid = std::process::id();
    let own_root = procs.app_root(own_pid);
    let mut apps: BTreeMap<u32, AudioApp> = BTreeMap::new();

    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for d in 0..devices.GetCount()? {
            let device = devices.Item(d)?;
            let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let sessions = mgr.GetSessionEnumerator()?;
            for s in 0..sessions.GetCount()? {
                let ctl = sessions.GetSession(s)?;
                let Ok(ctl2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                if ctl2.IsSystemSoundsSession() == S_OK {
                    continue;
                }
                let pid = ctl2.GetProcessId().unwrap_or(0);
                if pid == 0 {
                    continue;
                }
                if procs.get(pid).is_none() {
                    // Novo processo aberto recentemente: força atualização imediata da tabela.
                    procs = std::sync::Arc::new(ProcessTable::snapshot()?);
                }
                let root = procs.app_root(pid);
                // Inclui o WebView2 do próprio ArcaCast (sons da interface), que é processo filho nosso.
                if root == own_root || procs.descends_from(pid, own_pid) {
                    continue;
                }
                let active = ctl.GetState().map(|st| st == AudioSessionStateActive).unwrap_or(false);
                let peak = ctl
                    .cast::<IAudioMeterInformation>()
                    .and_then(|m| m.GetPeakValue())
                    .unwrap_or(0.0);
                let exe = procs.get(root).map(|p| p.exe.clone()).unwrap_or_else(|| format!("pid {root}"));
                let app = apps.entry(root).or_insert_with(|| AudioApp {
                    root_pid: root,
                    name: friendly_name(&exe),
                    exe,
                    session_pids: Vec::new(),
                    active: false,
                    peak: 0.0,
                });
                if !app.session_pids.contains(&pid) {
                    app.session_pids.push(pid);
                }
                app.active |= active;
                app.peak = app.peak.max(peak);
            }
        }
    }
    for (root, exe) in windowed_apps() {
        if root == own_root || root == 0 || procs.descends_from(root, own_pid) {
            continue;
        }
        // Mesmo app com outra raiz (ex.: segunda instância) já listado pela sessão de áudio: não duplica.
        if apps.values().any(|a| a.exe.eq_ignore_ascii_case(&exe)) {
            continue;
        }
        apps.entry(root).or_insert_with(|| AudioApp {
            root_pid: root,
            name: friendly_name(&exe),
            exe,
            session_pids: Vec::new(),
            active: false,
            peak: 0.0,
        });
    }
    let mut out: Vec<_> = apps.into_values().collect();
    // Tocando agora primeiro; depois quem já abriu áudio; depois o resto, em ordem alfabética.
    out.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then((!b.session_pids.is_empty()).cmp(&!a.session_pids.is_empty()))
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}
