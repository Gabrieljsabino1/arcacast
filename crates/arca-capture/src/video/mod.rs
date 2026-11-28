//! Captura de vídeo: WGC -> textura BGRA -> NV12 na GPU (zero cópia para a CPU).

mod camera;
mod convert;
mod d3d;
mod snapshot;
mod targets;
mod wgc;

pub use convert::Nv12Converter;
pub use snapshot::{snapshot, snapshot_with, Downscaler};
pub use d3d::D3D;
pub use targets::{list_monitors, list_windows, CaptureTarget};
pub use camera::{list_cameras, CameraCapture, CameraInfo};
pub use wgc::{CapturedFrame, ScreenCapture};

/// Fonte de quadros da transmissão: tela/janela (WGC) ou câmera (Media Foundation).
pub enum VideoSource {
    Screen(ScreenCapture),
    Camera(CameraCapture),
}

impl VideoSource {
    pub fn start(d3d: &D3D, target: &CaptureTarget, show_cursor: bool) -> anyhow::Result<Self> {
        Ok(match target {
            CaptureTarget::Camera { id, .. } => Self::Camera(CameraCapture::start(d3d, id)?),
            _ => Self::Screen(ScreenCapture::start(d3d, target, show_cursor)?),
        })
    }

    pub fn next_frame(&mut self, timeout: std::time::Duration) -> anyhow::Result<Option<CapturedFrame>> {
        match self {
            Self::Screen(s) => s.next_frame(timeout),
            Self::Camera(c) => c.next_frame(timeout),
        }
    }
}

/// Tamanho de saída (pares) que cabe em `max_h` linhas preservando a proporção da fonte.
pub fn output_size(src_w: u32, src_h: u32, max_h: u32) -> (u32, u32) {
    if src_h <= max_h {
        return (src_w & !1, src_h & !1);
    }
    let w = (src_w as u64 * max_h as u64 / src_h as u64) as u32;
    (w & !1, max_h & !1)
}
