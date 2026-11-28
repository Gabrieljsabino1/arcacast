//! Miniaturas aceleradas por GPU: redimensiona na própria GPU via `ID3D11VideoProcessor`
//! para uma textura pequena (~500 KB) antes de mapear para a CPU e comprimir em JPEG.
//! Possui fallback automático para downscale em CPU caso o driver recuse saída BGRA.

use std::time::Duration;

use anyhow::{anyhow, Result};
use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Texture2D, ID3D11VideoContext1, ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_USAGE_STAGING, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};

use super::d3d::D3D;
use super::targets::CaptureTarget;
use super::wgc::ScreenCapture;

struct GpuScaler {
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    target: ID3D11Texture2D,
    out_view: ID3D11VideoProcessorOutputView,
    staging: ID3D11Texture2D,
    tw: u32,
    th: u32,
}

/// Reduz texturas BGRA para miniaturas JPEG reaproveitando superfícies D3D11 pequenas.
pub struct Downscaler {
    gpu: Option<GpuScaler>,
    gpu_failed: bool,
    cpu_staging: Option<(ID3D11Texture2D, u32, u32)>,
}

// Seguro pois `D3D` habilita `ID3D11Multithread::SetMultithreadProtected(true)` e `Downscaler` fica atrás de Mutex.
unsafe impl Send for Downscaler {}
unsafe impl Sync for Downscaler {}

impl Default for Downscaler {
    fn default() -> Self {
        Self::new()
    }
}

impl Downscaler {
    pub fn new() -> Self {
        Self { gpu: None, gpu_failed: false, cpu_staging: None }
    }

    /// Reduz o retângulo `cw x ch` de `tex` (BGRA) para caber em `max_w x max_h` e devolve um JPEG.
    pub fn jpeg(&mut self, d3d: &D3D, tex: &ID3D11Texture2D, cw: u32, ch: u32, max_w: u32, max_h: u32) -> Result<Vec<u8>> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { tex.GetDesc(&mut desc) };
        let cw = cw.min(desc.Width).max(1);
        let ch = ch.min(desc.Height).max(1);
        let scale = (max_w as f64 / cw as f64).min(max_h as f64 / ch as f64).min(1.0);
        let tw = (((cw as f64 * scale) as u32) & !1).max(2);
        let th = (((ch as f64 * scale) as u32) & !1).max(2);

        if !self.gpu_failed {
            match unsafe { self.try_gpu_jpeg(d3d, tex, cw, ch, tw, th) } {
                Ok(jpeg) => return Ok(jpeg),
                Err(e) => {
                    tracing::debug!("downscale GPU indisponível, usando fallback CPU: {e:#}");
                    self.gpu_failed = true;
                    self.gpu = None;
                }
            }
        }
        unsafe { self.cpu_jpeg(d3d, tex, &desc, cw, ch, tw, th) }
    }

    unsafe fn try_gpu_jpeg(&mut self, d3d: &D3D, tex: &ID3D11Texture2D, cw: u32, ch: u32, tw: u32, th: u32) -> Result<Vec<u8>> {
        let video_device: ID3D11VideoDevice = d3d.device.cast()?;
        let video_context: ID3D11VideoContext1 = d3d.context.cast()?;

        let need_recreate = !matches!(&self.gpu, Some(g) if g.tw == tw && g.th == th);
        if need_recreate {
            let vp_desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: DXGI_RATIONAL { Numerator: 30, Denominator: 1 },
                InputWidth: cw.max(3840),
                InputHeight: ch.max(2160),
                OutputFrameRate: DXGI_RATIONAL { Numerator: 30, Denominator: 1 },
                OutputWidth: tw,
                OutputHeight: th,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            };
            let enumerator = video_device.CreateVideoProcessorEnumerator(&vp_desc)?;
            let processor = video_device.CreateVideoProcessor(&enumerator, 0)?;
            video_context.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            video_context.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            video_context.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            video_context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);

            let rt_desc = D3D11_TEXTURE2D_DESC {
                Width: tw,
                Height: th,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut target = None;
            d3d.device.CreateTexture2D(&rt_desc, None, Some(&mut target))?;
            let target = target.ok_or_else(|| anyhow!("target BGRA"))?;

            let out_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
            };
            let mut out_view = None;
            video_device.CreateVideoProcessorOutputView(&target, &enumerator, &out_desc, Some(&mut out_view))?;
            let out_view = out_view.ok_or_else(|| anyhow!("out_view BGRA"))?;

            let st_desc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                ..rt_desc
            };
            let mut staging = None;
            d3d.device.CreateTexture2D(&st_desc, None, Some(&mut staging))?;
            let staging = staging.ok_or_else(|| anyhow!("staging pequena"))?;

            self.gpu = Some(GpuScaler { enumerator, processor, target, out_view, staging, tw, th });
        }

        let g = self.gpu.as_ref().unwrap();
        let src_rect = RECT { left: 0, top: 0, right: cw as i32, bottom: ch as i32 };
        let dst_rect = RECT { left: 0, top: 0, right: tw as i32, bottom: th as i32 };
        video_context.VideoProcessorSetStreamSourceRect(&g.processor, 0, true, Some(&src_rect));
        video_context.VideoProcessorSetStreamDestRect(&g.processor, 0, true, Some(&dst_rect));
        video_context.VideoProcessorSetOutputTargetRect(&g.processor, true, Some(&dst_rect));

        let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 },
            },
        };
        let mut in_view = None;
        video_device.CreateVideoProcessorInputView(tex, &g.enumerator, &in_desc, Some(&mut in_view))?;
        let stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: std::mem::ManuallyDrop::new(in_view),
            ..Default::default()
        };
        let streams = [stream];
        let blt = video_context.VideoProcessorBlt(&g.processor, &g.out_view, 0, &streams);
        let [s] = streams;
        drop(std::mem::ManuallyDrop::into_inner(s.pInputSurface));
        blt?;

        // Copia apenas ~500 KB (480x270) em vez da textura 1080p/4K inteira!
        d3d.context.CopyResource(&g.staging, &g.target);
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        d3d.context.Map(&g.staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let row_bytes = (tw * 4) as usize;
        let pitch = map.RowPitch as usize;
        let jpeg = if pitch == row_bytes {
            let slice = std::slice::from_raw_parts(map.pData as *const u8, row_bytes * th as usize);
            encode_jpeg(slice, tw, th)
        } else {
            let src = std::slice::from_raw_parts(map.pData as *const u8, pitch * th as usize);
            let mut tight = Vec::with_capacity(row_bytes * th as usize);
            for y in 0..th as usize {
                tight.extend_from_slice(&src[y * pitch..y * pitch + row_bytes]);
            }
            encode_jpeg(&tight, tw, th)
        };
        d3d.context.Unmap(&g.staging, 0);
        jpeg
    }

    unsafe fn cpu_jpeg(
        &mut self,
        d3d: &D3D,
        tex: &ID3D11Texture2D,
        desc: &D3D11_TEXTURE2D_DESC,
        cw: u32,
        ch: u32,
        tw: u32,
        th: u32,
    ) -> Result<Vec<u8>> {
        let need_new = !matches!(&self.cpu_staging, Some((_, w, h)) if *w == desc.Width && *h == desc.Height);
        if need_new {
            let sdesc = D3D11_TEXTURE2D_DESC {
                Usage: D3D11_USAGE_STAGING,
                BindFlags: 0,
                CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                MiscFlags: 0,
                MipLevels: 1,
                ArraySize: 1,
                ..*desc
            };
            let mut t = None;
            d3d.device.CreateTexture2D(&sdesc, None, Some(&mut t))?;
            self.cpu_staging = Some((t.ok_or_else(|| anyhow!("staging"))?, desc.Width, desc.Height));
        }
        let (staging, _, _) = self.cpu_staging.as_ref().unwrap();
        d3d.context.CopyResource(staging, tex);
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        d3d.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let src = std::slice::from_raw_parts(map.pData as *const u8, (map.RowPitch * desc.Height) as usize);
        let out = box_downscale(src, map.RowPitch as usize, cw, ch, tw, th);
        d3d.context.Unmap(staging, 0);
        encode_jpeg(&out, tw, th)
    }
}

/// Média de até 4x4 amostras por pixel de saída (fallback CPU).
fn box_downscale(src: &[u8], pitch: usize, cw: u32, ch: u32, tw: u32, th: u32) -> Vec<u8> {
    let mut out = vec![0u8; (tw * th * 4) as usize];
    let fx = cw as f64 / tw as f64;
    let fy = ch as f64 / th as f64;
    let sx = (fx.ceil() as u32).clamp(1, 4);
    let sy = (fy.ceil() as u32).clamp(1, 4);
    for y in 0..th {
        for x in 0..tw {
            let (mut b, mut g, mut r, mut n) = (0u32, 0u32, 0u32, 0u32);
            for j in 0..sy {
                let py = ((y as f64 + (j as f64 + 0.5) / sy as f64) * fy) as usize;
                let row = py.min(ch as usize - 1) * pitch;
                for i in 0..sx {
                    let px = ((x as f64 + (i as f64 + 0.5) / sx as f64) * fx) as usize;
                    let o = row + px.min(cw as usize - 1) * 4;
                    b += src[o] as u32;
                    g += src[o + 1] as u32;
                    r += src[o + 2] as u32;
                    n += 1;
                }
            }
            let o = ((y * tw + x) * 4) as usize;
            out[o] = (b / n) as u8;
            out[o + 1] = (g / n) as u8;
            out[o + 2] = (r / n) as u8;
            out[o + 3] = 255;
        }
    }
    out
}

fn encode_jpeg(bgra: &[u8], w: u32, h: u32) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let enc = jpeg_encoder::Encoder::new(&mut buf, 78);
    enc.encode(bgra, w as u16, h as u16, jpeg_encoder::ColorType::Bgra)?;
    Ok(buf)
}

/// Captura miniatura usando um `Downscaler` reaproveitado.
pub fn snapshot_with(scaler: &mut Downscaler, d3d: &D3D, target: &CaptureTarget, max_w: u32, max_h: u32) -> Result<Option<Vec<u8>>> {
    if !target.is_visible() {
        return Ok(None);
    }
    let mut cap = ScreenCapture::start(d3d, target, false)?;
    let Some(frame) = cap.next_frame(Duration::from_millis(350))? else { return Ok(None) };
    let jpeg = scaler.jpeg(d3d, &frame.texture, frame.width, frame.height, max_w, max_h)?;
    Ok(Some(jpeg))
}

/// Uma miniatura avulsa de uma janela/monitor (None se minimizada ou não renderizar).
pub fn snapshot(d3d: &D3D, target: &CaptureTarget, max_w: u32, max_h: u32) -> Result<Option<Vec<u8>>> {
    snapshot_with(&mut Downscaler::new(), d3d, target, max_w, max_h)
}
