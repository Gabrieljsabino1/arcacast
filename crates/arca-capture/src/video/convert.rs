//! BGRA (tamanho variável) -> NV12 (tamanho fixo do encoder) na GPU, com letterbox.

use anyhow::{anyhow, Result};
use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Texture2D, ID3D11VideoContext1, ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorOutputView, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEX2D_VPIV,
    D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_VIDEO_COLOR, D3D11_VIDEO_COLOR_0,
    D3D11_VIDEO_COLOR_YCbCrA, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_STREAM,
    D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709, DXGI_FORMAT_NV12,
    DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};

use super::d3d::D3D;

/// Quantas texturas NV12 em rodízio (o encoder assíncrono pode segurar algumas).
const RING: usize = 4;

pub struct Nv12Converter {
    d3d: D3D,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext1,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
    outputs: Vec<(ID3D11Texture2D, ID3D11VideoProcessorOutputView)>,
    next: usize,
    pub width: u32,
    pub height: u32,
    max_in: (u32, u32),
    last_src: (u32, u32),
}

impl Nv12Converter {
    /// `width`/`height` devem ser pares (exigência do NV12/encoder).
    pub fn new(d3d: &D3D, width: u32, height: u32) -> Result<Self> {
        unsafe {
            let video_device: ID3D11VideoDevice = d3d.device.cast()?;
            let video_context: ID3D11VideoContext1 = d3d.context.cast()?;
            let max_in = (width.max(3840), height.max(2160));
            let (enumerator, processor) = create_processor(&video_device, &video_context, max_in.0, max_in.1, width, height)?;

            let mut outputs = Vec::with_capacity(RING);
            for _ in 0..RING {
                let tex_desc = D3D11_TEXTURE2D_DESC {
                    Width: width,
                    Height: height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_NV12,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: 0,
                };
                let mut tex = None;
                d3d.device.CreateTexture2D(&tex_desc, None, Some(&mut tex))?;
                let tex = tex.ok_or_else(|| anyhow!("CreateTexture2D NV12"))?;
                let view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                    ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
                };
                let mut view = None;
                video_device.CreateVideoProcessorOutputView(&tex, &enumerator, &view_desc, Some(&mut view))?;
                outputs.push((tex, view.ok_or_else(|| anyhow!("output view"))?));
            }
            Ok(Self {
                d3d: d3d.clone(),
                video_device,
                video_context,
                enumerator,
                processor,
                outputs,
                next: 0,
                width,
                height,
                max_in,
                last_src: (0, 0),
            })
        }
    }

    /// Converte o retângulo `src_w x src_h` de `src` para a próxima textura NV12 do rodízio.
    pub fn convert(&mut self, src: &ID3D11Texture2D, src_w: u32, src_h: u32) -> Result<ID3D11Texture2D> {
        unsafe {
            if src_w > self.max_in.0 || src_h > self.max_in.1 {
                self.max_in = (src_w.max(self.max_in.0), src_h.max(self.max_in.1));
                let (enumerator, processor) = create_processor(
                    &self.video_device,
                    &self.video_context,
                    self.max_in.0,
                    self.max_in.1,
                    self.width,
                    self.height,
                )?;
                self.enumerator = enumerator;
                self.processor = processor;
                for (tex, view) in &mut self.outputs {
                    let view_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                        ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                        Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 } },
                    };
                    let mut new_view = None;
                    self.video_device.CreateVideoProcessorOutputView(&*tex, &self.enumerator, &view_desc, Some(&mut new_view))?;
                    *view = new_view.ok_or_else(|| anyhow!("output view"))?;
                }
                self.last_src = (0, 0);
            }
            if self.last_src != (src_w, src_h) {
                self.last_src = (src_w, src_h);
                let src_rect = RECT { left: 0, top: 0, right: src_w as i32, bottom: src_h as i32 };
                let dst = letterbox(src_w, src_h, self.width, self.height);
                self.video_context.VideoProcessorSetStreamSourceRect(&self.processor, 0, true, Some(&src_rect));
                self.video_context.VideoProcessorSetStreamDestRect(&self.processor, 0, true, Some(&dst));
                let full = RECT { left: 0, top: 0, right: self.width as i32, bottom: self.height as i32 };
                self.video_context.VideoProcessorSetOutputTargetRect(&self.processor, true, Some(&full));
            }
            let in_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: 0 },
                },
            };
            let mut in_view = None;
            self.video_device.CreateVideoProcessorInputView(src, &self.enumerator, &in_desc, Some(&mut in_view))?;
            let (tex, out_view) = &self.outputs[self.next];
            self.next = (self.next + 1) % RING;
            let stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: std::mem::ManuallyDrop::new(in_view),
                ..Default::default()
            };
            let streams = [stream];
            let r = self.video_context.VideoProcessorBlt(&self.processor, out_view, 0, &streams);
            let [s] = streams;
            drop(std::mem::ManuallyDrop::into_inner(s.pInputSurface));
            r?;
            let _ = &self.d3d;
            Ok(tex.clone())
        }
    }
}

unsafe fn create_processor(
    video_device: &ID3D11VideoDevice,
    video_context: &ID3D11VideoContext1,
    in_w: u32,
    in_h: u32,
    out_w: u32,
    out_h: u32,
) -> Result<(ID3D11VideoProcessorEnumerator, ID3D11VideoProcessor)> {
    let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
        InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
        InputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
        InputWidth: in_w,
        InputHeight: in_h,
        OutputFrameRate: DXGI_RATIONAL { Numerator: 60, Denominator: 1 },
        OutputWidth: out_w,
        OutputHeight: out_h,
        Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
    };
    let enumerator = video_device.CreateVideoProcessorEnumerator(&desc)?;
    let processor = video_device.CreateVideoProcessor(&enumerator, 0)?;

    video_context.VideoProcessorSetStreamColorSpace1(&processor, 0, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
    video_context.VideoProcessorSetOutputColorSpace1(&processor, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709);
    video_context.VideoProcessorSetStreamFrameFormat(&processor, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
    video_context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
    // Preto em YCbCr limitado (Y=16, Cb=Cr=128) para as barras do letterbox.
    let black = D3D11_VIDEO_COLOR {
        Anonymous: D3D11_VIDEO_COLOR_0 {
            YCbCr: D3D11_VIDEO_COLOR_YCbCrA { Y: 16.0 / 255.0, Cb: 0.5, Cr: 0.5, A: 1.0 },
        },
    };
    video_context.VideoProcessorSetOutputBackgroundColor(&processor, true, &black);
    Ok((enumerator, processor))
}

/// Maior retângulo com a proporção da fonte que cabe no destino, centralizado e com coordenadas pares.
fn letterbox(sw: u32, sh: u32, dw: u32, dh: u32) -> RECT {
    let scale = (dw as f64 / sw as f64).min(dh as f64 / sh as f64);
    let w = ((sw as f64 * scale) as i32) & !1;
    let h = ((sh as f64 * scale) as i32) & !1;
    let x = ((dw as i32 - w) / 2) & !1;
    let y = ((dh as i32 - h) / 2) & !1;
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

#[cfg(test)]
mod tests {
    use super::letterbox;

    #[test]
    fn letterbox_keeps_aspect() {
        let r = letterbox(1920, 1080, 1280, 720);
        assert_eq!((r.left, r.top, r.right, r.bottom), (0, 0, 1280, 720));
        let r = letterbox(1000, 1000, 1280, 720);
        assert_eq!((r.right - r.left, r.bottom - r.top), (720, 720));
        assert_eq!(r.left, 280);
    }
}
