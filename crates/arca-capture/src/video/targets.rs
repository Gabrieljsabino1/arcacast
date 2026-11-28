//! Enumeração de alvos de captura: monitores e janelas.

use anyhow::Result;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, GA_ROOT, GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
};

use crate::process::ProcessTable;

#[derive(Debug, Clone)]
pub enum CaptureTarget {
    Monitor { handle: isize, name: String, width: i32, height: i32, primary: bool },
    Window { handle: isize, title: String, pid: u32, exe: String, app_root_pid: u32 },
    /// Webcam: `id` é o link simbólico do dispositivo.
    Camera { id: String, name: String },
}

impl CaptureTarget {
    pub fn monitor(&self) -> HMONITOR {
        match self {
            CaptureTarget::Monitor { handle, .. } => HMONITOR(*handle as _),
            CaptureTarget::Window { handle, .. } => unsafe {
                MonitorFromWindow(HWND(*handle as _), MONITOR_DEFAULTTONEAREST)
            },
            // Sem monitor: o device D3D usa o adaptador padrão.
            CaptureTarget::Camera { .. } => HMONITOR::default(),
        }
    }

    /// A janela ainda existe? (monitores sempre existem enquanto conectados)
    pub fn is_alive(&self) -> bool {
        match self {
            CaptureTarget::Monitor { .. } | CaptureTarget::Camera { .. } => true,
            CaptureTarget::Window { handle, .. } => unsafe { IsWindow(Some(HWND(*handle as _))).as_bool() },
        }
    }

    /// Visível e não minimizada (uma janela minimizada não gera frames).
    pub fn is_visible(&self) -> bool {
        match self {
            CaptureTarget::Monitor { .. } | CaptureTarget::Camera { .. } => true,
            CaptureTarget::Window { handle, .. } => unsafe {
                let h = HWND(*handle as _);
                IsWindow(Some(h)).as_bool() && IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool()
            },
        }
    }

    pub fn hwnd(&self) -> Option<isize> {
        match self {
            CaptureTarget::Window { handle, .. } => Some(*handle),
            _ => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            CaptureTarget::Monitor { name, width, height, primary, .. } => {
                format!("{name} {width}x{height}{}", if *primary { " (principal)" } else { "" })
            }
            CaptureTarget::Window { title, exe, .. } => format!("{title} — {exe}"),
            CaptureTarget::Camera { name, .. } => format!("{name} (câmera)"),
        }
    }
}

pub fn list_monitors() -> Result<Vec<CaptureTarget>> {
    unsafe extern "system" fn cb(mon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<CaptureTarget>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(mon, &mut info as *mut _ as *mut MONITORINFO) }.as_bool() {
            let r = info.monitorInfo.rcMonitor;
            let len = info.szDevice.iter().position(|&c| c == 0).unwrap_or(info.szDevice.len());
            out.push(CaptureTarget::Monitor {
                handle: mon.0 as isize,
                name: String::from_utf16_lossy(&info.szDevice[..len]).trim_start_matches("\\\\.\\").to_string(),
                width: r.right - r.left,
                height: r.bottom - r.top,
                primary: info.monitorInfo.dwFlags & 1 != 0,
            });
        }
        true.into()
    }
    let mut out: Vec<CaptureTarget> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(cb), LPARAM(&mut out as *mut _ as isize));
    }
    // Garante que o monitor principal seja sempre o primeiro à esquerda ("Monitor 1 · Principal").
    out.sort_by_key(|m| !matches!(m, CaptureTarget::Monitor { primary: true, .. }));
    Ok(out)
}

/// Janelas de aplicativo visíveis (o que faria sentido compartilhar).
pub fn list_windows() -> Result<Vec<CaptureTarget>> {
    unsafe extern "system" fn cb(hwnd: HWND, data: LPARAM) -> BOOL {
        let out = unsafe { &mut *(data.0 as *mut Vec<(HWND, String, u32)>) };
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || GetAncestor(hwnd, GA_ROOT) != hwnd {
                return true.into();
            }
            if GetWindow(hwnd, GW_OWNER).map(|o| !o.is_invalid()).unwrap_or(false) {
                return true.into();
            }
            if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
                return true.into();
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
            if cloaked != 0 {
                return true.into();
            }
            let len = GetWindowTextLengthW(hwnd);
            if len == 0 {
                return true.into();
            }
            let mut buf = vec![0u16; len as usize + 1];
            let n = GetWindowTextW(hwnd, &mut buf);
            let title = String::from_utf16_lossy(&buf[..n as usize]);
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != std::process::id() {
                out.push((hwnd, title, pid));
            }
        }
        true.into()
    }
    let mut raw: Vec<(HWND, String, u32)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut raw as *mut _ as isize));
    }
    let procs = ProcessTable::snapshot()?;
    Ok(raw
        .into_iter()
        .filter(|(_, t, _)| t != "Program Manager")
        .map(|(hwnd, title, pid)| {
            let root = procs.app_root(pid);
            CaptureTarget::Window {
                handle: hwnd.0 as isize,
                title,
                pid,
                exe: procs.get(pid).map(|p| p.exe.clone()).unwrap_or_default(),
                app_root_pid: root,
            }
        })
        .collect())
}
