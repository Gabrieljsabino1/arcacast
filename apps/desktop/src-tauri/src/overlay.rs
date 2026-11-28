//! Indicador "AO VIVO" discreto sobre o que está sendo transmitido.
//!
//! Otimizações v0.3:
//! - Criado sob demanda apenas quando uma transmissão começa e destruído ao parar (0 MB extras na bandeja).
//! - Centralização corrigida para escala de DPI do Windows (125%, 150%, 200%).
//! - Cache de coordenadas `(x, y)` e de JSON: zero chamadas `set_position` ou `emit_to` quando nada mudou.

use std::sync::atomic::Ordering;
use std::time::Duration;

use arca_capture::video::CaptureTarget;
use serde_json::json;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetForegroundWindow, IsIconic, IsWindow, IsWindowVisible, SetWindowDisplayAffinity, GA_ROOTOWNER,
    WDA_EXCLUDEFROMCAPTURE,
};

use crate::state::AppState;

pub const LABEL: &str = "overlay";
const PILL: (f64, f64) = (300.0, 44.0);
const CARD: (f64, f64) = (364.0, 104.0);

pub fn ensure_created(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    if let Some(w) = app.get_webview_window(LABEL) {
        return Ok(w);
    }
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html#overlay".into()))
        .title("ArcaCast — ao vivo")
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .shadow(false)
        .focused(false)
        .visible(false)
        .inner_size(PILL.0, PILL.1)
        .build()?;
    if let Ok(h) = w.hwnd() {
        unsafe {
            let _ = SetWindowDisplayAffinity(HWND(h.0 as _), WDA_EXCLUDEFROMCAPTURE);
        }
    }
    let _ = w.set_ignore_cursor_events(true);
    Ok(w)
}

pub fn destroy(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.destroy();
    }
}

fn rect_of(target: &CaptureTarget) -> Option<RECT> {
    unsafe {
        match target {
            CaptureTarget::Window { handle, .. } => {
                let h = HWND(*handle as _);
                if !IsWindow(Some(h)).as_bool() || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
                    return None;
                }
                let mut r = RECT::default();
                DwmGetWindowAttribute(
                    h,
                    DWMWA_EXTENDED_FRAME_BOUNDS,
                    &mut r as *mut _ as *mut _,
                    std::mem::size_of::<RECT>() as u32,
                )
                .ok()?;
                Some(r)
            }
            CaptureTarget::Camera { .. } => None,
            CaptureTarget::Monitor { handle, .. } => {
                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                GetMonitorInfoW(HMONITOR(*handle as _), &mut mi).as_bool().then_some(mi.rcMonitor)
            }
        }
    }
}

fn target_in_front(target: &CaptureTarget, overlay: &WebviewWindow) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        let root = GetAncestor(fg, GA_ROOTOWNER);
        if let Ok(o) = overlay.hwnd() {
            if fg.0 as isize == o.0 as isize {
                return true;
            }
        }
        match target {
            CaptureTarget::Window { handle, .. } => fg.0 as isize == *handle || root.0 as isize == *handle,
            CaptureTarget::Monitor { .. } => true,
            CaptureTarget::Camera { .. } => false,
        }
    }
}

pub fn spawn_tracker(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut shown = false;
        let mut interactive = false;
        let mut last_pos: Option<(i32, i32)> = None;
        let mut last_payload: Option<String> = None;

        loop {
            let hosting = app.state::<AppState>().hosting.load(Ordering::Acquire);
            if !hosting {
                shown = false;
                interactive = false;
                last_pos = None;
                last_payload = None;
                tokio::time::sleep(Duration::from_millis(400)).await;
                continue;
            }

            tokio::time::sleep(Duration::from_millis(140)).await;
            let Some(overlay) = app.get_webview_window(LABEL) else { continue };
            let state = app.state::<AppState>();
            let target = state.host_target.lock().unwrap().clone();
            let Some(target) = target else {
                if shown {
                    let _ = overlay.hide();
                    shown = false;
                }
                continue;
            };

            let pending = state.all_pending_requests();
            let want_interactive = !pending.is_empty();
            let rect = rect_of(&target).filter(|_| want_interactive || target_in_front(&target, &overlay));

            let members = state.media.members();
            let payload = json!({
                "viewers": members.len(),
                "names": members.iter().map(|m| m.name.clone()).collect::<Vec<_>>(),
                "pending": pending.iter().map(|p| json!({"id": p.id.to_string(), "name": p.name, "color": p.color})).collect::<Vec<_>>(),
            });
            let serialized = payload.to_string();
            if last_payload.as_ref() != Some(&serialized) {
                let _ = app.emit_to(LABEL, "overlay-state", payload);
                last_payload = Some(serialized);
            }

            let logical_w = if want_interactive { CARD.0 } else { PILL.0 };
            let logical_h = if want_interactive { CARD.1 } else { PILL.1 };
            if want_interactive != interactive {
                interactive = want_interactive;
                let _ = overlay.set_ignore_cursor_events(!interactive);
                let _ = overlay.set_size(LogicalSize::new(logical_w, logical_h));
                last_pos = None;
            }

            match rect {
                Some(r) => {
                    let scale = overlay.scale_factor().unwrap_or(1.0);
                    let phys_w = (logical_w * scale).round() as i32;
                    let x = r.left + ((r.right - r.left) - phys_w) / 2;
                    let y = r.top + (8.0 * scale).round() as i32;
                    if last_pos != Some((x, y)) {
                        let _ = overlay.set_position(PhysicalPosition::new(x, y));
                        last_pos = Some((x, y));
                    }
                    if !shown {
                        let _ = overlay.show();
                        shown = true;
                    }
                }
                None => {
                    if shown {
                        let _ = overlay.hide();
                        shown = false;
                    }
                }
            }
        }
    });
}
