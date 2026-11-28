//! Nome amigável ("Google Chrome") e ícone de um executável, para a UI.

use std::collections::HashMap;
use std::sync::Mutex;

use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL, HICON};

/// Caminho completo do executável de um processo.
pub fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// "FileDescription" do recurso de versão (ex.: "Google Chrome", "Discord").
pub fn file_description(path: &str) -> Option<String> {
    unsafe {
        let wpath = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&wpath, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&wpath, None, size, data.as_mut_ptr() as *mut _).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let langs: Vec<(u16, u16)> =
            if VerQueryValueW(data.as_ptr() as *const _, &HSTRING::from("\\VarFileInfo\\Translation"), &mut ptr, &mut len).as_bool() && len >= 4 {
                std::slice::from_raw_parts(ptr as *const u16, (len / 2) as usize).chunks(2).map(|c| (c[0], c[1])).collect()
            } else {
                vec![(0x0409, 0x04B0)]
            };
        for (lang, cp) in langs.into_iter().chain([(0x0409, 0x04B0), (0x0409, 0x04E4)]) {
            let key = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\FileDescription"));
            if VerQueryValueW(data.as_ptr() as *const _, &key, &mut ptr, &mut len).as_bool() && len > 1 {
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr as *const u16, len as usize - 1));
                let s = s.trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
}

/// Ícone 32x32 do executável em PNG.
pub fn icon_png(path: &str) -> Option<Vec<u8>> {
    const S: i32 = 32;
    unsafe {
        let mut large = HICON::default();
        let n = ExtractIconExW(PCWSTR(HSTRING::from(path).as_ptr()), 0, Some(&mut large), None, 1);
        if n == 0 || large.is_invalid() {
            return None;
        }
        let dc = CreateCompatibleDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: S,
                biHeight: -S,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(dc);
            let _ = DestroyIcon(large);
            return None;
        };
        let old = SelectObject(dc, HGDIOBJ(dib.0));
        let _ = DrawIconEx(dc, 0, 0, large, S, S, 0, None, DI_NORMAL);
        let px = std::slice::from_raw_parts(bits as *const u8, (S * S * 4) as usize);
        let has_alpha = px.chunks(4).any(|p| p[3] != 0);
        let mut rgba = Vec::with_capacity(px.len());
        for p in px.chunks(4) {
            let a = if has_alpha { p[3] } else if p[0] | p[1] | p[2] != 0 { 255 } else { 0 };
            rgba.extend_from_slice(&[p[2], p[1], p[0], a]);
        }
        SelectObject(dc, old);
        let _ = DeleteObject(HGDIOBJ(dib.0));
        let _ = DeleteDC(dc);
        let _ = DestroyIcon(large);
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, S as u32, S as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().ok()?;
            w.write_image_data(&rgba).ok()?;
        }
        Some(out)
    }
}

#[derive(Clone, Debug, Default)]
pub struct AppMeta {
    pub path: Option<String>,
    pub display_name: Option<String>,
}

/// Nome e caminho de um processo, com cache (o FileDescription não muda).
pub fn app_meta(pid: u32) -> AppMeta {
    static CACHE: std::sync::OnceLock<Mutex<HashMap<String, Option<String>>>> = std::sync::OnceLock::new();
    let Some(path) = exe_path(pid) else { return AppMeta::default() };
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let name = {
        let mut c = cache.lock().unwrap();
        c.entry(path.clone()).or_insert_with(|| file_description(&path)).clone()
    };
    AppMeta { path: Some(path), display_name: name }
}
