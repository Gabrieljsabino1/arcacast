//! Ícone na bandeja: abrir/sair, e indicador vermelho-laranja quando há transmissão ativa.

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

const IDLE: &[u8] = include_bytes!("../icons/tray-idle.png");
const LIVE: &[u8] = include_bytes!("../icons/tray-live.png");

pub fn create(app: &AppHandle) -> tauri::Result<TrayIcon> {
    let open = MenuItem::with_id(app, "open", "Abrir ArcaCast", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    TrayIconBuilder::with_id("main")
        .icon(Image::from_bytes(IDLE)?)
        .tooltip("ArcaCast")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, ev| match ev.id().as_ref() {
            "open" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                show_main(tray.app_handle());
            }
        })
        .build(app)
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
        let _ = tauri::Emitter::emit(app, "window-visibility", true);
    }
}

/// Pedido de entrada pendente: avisa no tooltip da bandeja.
pub fn set_pending(app: &AppHandle, name: Option<&str>) {
    if let Some(tray) = app.tray_by_id("main") {
        let tip = match name {
            Some(n) => format!("ArcaCast — {n} quer assistir"),
            None => "ArcaCast — AO VIVO".to_string(),
        };
        let _ = tray.set_tooltip(Some(tip));
    }
}

pub fn set_live(app: &AppHandle, live: bool, detail: &str) {
    if let Some(tray) = app.tray_by_id("main") {
        if let Ok(img) = Image::from_bytes(if live { LIVE } else { IDLE }) {
            let _ = tray.set_icon(Some(img));
        }
        let tip = if live { format!("ArcaCast — AO VIVO {detail}") } else { "ArcaCast".to_string() };
        let _ = tray.set_tooltip(Some(tip));
    }
}
