use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use arca_capture::video::{
    list_cameras, list_monitors, list_windows, output_size, CaptureTarget, Nv12Converter, ScreenCapture, VideoSource, D3D,
};
use arca_codec::bitstream::h264_nal_types;
use arca_codec::{list_encoders, EncoderConfig, HwEncoder, VideoCodec};
use clap::{Subcommand, ValueEnum};

#[derive(Clone, Copy, ValueEnum)]
pub enum CodecArg {
    H264,
    Hevc,
    Av1,
}

impl From<CodecArg> for VideoCodec {
    fn from(c: CodecArg) -> Self {
        match c {
            CodecArg::H264 => VideoCodec::H264,
            CodecArg::Hevc => VideoCodec::Hevc,
            CodecArg::Av1 => VideoCodec::Av1,
        }
    }
}

#[derive(Subcommand)]
pub enum VideoCmd {
    /// Lista monitores e janelas que podem ser capturados
    Targets,
    /// Lista os encoders de hardware disponíveis
    Encoders,
    /// Captura e codifica por N segundos, gravando o bitstream cru
    Record {
        /// Índice do monitor (veja `targets`)
        #[arg(long, conflicts_with = "window")]
        monitor: Option<usize>,
        /// Parte do título da janela
        #[arg(long)]
        window: Option<String>,
        /// Índice da câmera (veja `targets`)
        #[arg(long, conflicts_with_all = ["window", "monitor"])]
        camera: Option<usize>,
        #[arg(long, value_enum, default_value = "h264")]
        codec: CodecArg,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(long, default_value_t = 60)]
        fps: u32,
        /// kbps
        #[arg(long, default_value_t = 8000)]
        bitrate: u32,
        #[arg(short, long, default_value_t = 5)]
        secs: u64,
        #[arg(short, long, default_value = "out/capture.h264")]
        out: PathBuf,
    },
}

pub fn run(cmd: VideoCmd) -> Result<()> {
    match cmd {
        VideoCmd::Targets => {
            println!("Monitores:");
            for (i, m) in list_monitors()?.iter().enumerate() {
                println!("  [{i}] {}", m.label());
            }
            println!("Janelas:");
            for w in list_windows()? {
                println!("  {}", w.label());
            }
            println!("Câmeras:");
            for (i, c) in list_cameras()?.iter().enumerate() {
                println!("  [{i}] {}", c.name);
            }
            Ok(())
        }
        VideoCmd::Encoders => {
            for e in list_encoders()? {
                println!("{:<6} {}  luid={:?}", e.codec.name(), e.name, e.adapter_luid);
            }
            Ok(())
        }
        VideoCmd::Record { monitor, window, camera, codec, height, fps, bitrate, secs, out } => {
            let target = match camera {
                Some(i) => {
                    let c = list_cameras()?.into_iter().nth(i).ok_or_else(|| anyhow::anyhow!("câmera {i} não existe"))?;
                    CaptureTarget::Camera { id: c.id, name: c.name }
                }
                None => pick_target(monitor, window)?,
            };
            record(target, codec.into(), height, fps, bitrate * 1000, secs, out)
        }
    }
}

fn pick_target(monitor: Option<usize>, window: Option<String>) -> Result<CaptureTarget> {
    if let Some(needle) = window {
        let n = needle.to_lowercase();
        return list_windows()?
            .into_iter()
            .find(|w| matches!(w, CaptureTarget::Window { title, .. } if title.to_lowercase().contains(&n)))
            .ok_or_else(|| anyhow::anyhow!("nenhuma janela com '{needle}' no título"));
    }
    let mons = list_monitors()?;
    let idx = monitor.unwrap_or_else(|| {
        mons.iter().position(|m| matches!(m, CaptureTarget::Monitor { primary: true, .. })).unwrap_or(0)
    });
    match mons.into_iter().nth(idx) {
        Some(m) => Ok(m),
        None => bail!("monitor {idx} não existe"),
    }
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p) as usize]
}

fn record(target: CaptureTarget, codec: VideoCodec, max_h: u32, fps: u32, bps: u32, secs: u64, out: PathBuf) -> Result<()> {
    if !ScreenCapture::is_supported() {
        bail!("Windows Graphics Capture não suportado neste sistema");
    }
    let d3d = D3D::new(Some(target.monitor()))?;
    println!("alvo: {}  | GPU: {}", target.label(), d3d.adapter_name);
    let mut cap = VideoSource::start(&d3d, &target, true)?;

    // Primeiro frame define o tamanho da saída.
    let first = loop {
        if let Some(f) = cap.next_frame(Duration::from_millis(500))? {
            break f;
        }
    };
    let (w, h) = output_size(first.width, first.height, max_h);
    drop(first);
    let mut conv = Nv12Converter::new(&d3d, w, h)?;
    let mut enc = HwEncoder::new(&d3d.device, d3d.adapter_luid, EncoderConfig { codec, width: w, height: h, fps, bitrate_bps: bps, compat: false, low_latency: true })?;
    println!("encoder: {} ({}) {w}x{h}@{fps} {} kbps", enc.info.name, codec.name(), bps / 1000);

    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::io::BufWriter::new(std::fs::File::create(&out)?);
    // Cabeçalho: "ARCV" + codec + largura + altura + fps. Depois: [u32 len][u8 key][i64 pts][dados]...
    file.write_all(b"ARCV")?;
    file.write_all(&[match codec { VideoCodec::H264 => 0u8, VideoCodec::Hevc => 1, VideoCodec::Av1 => 2 }])?;
    file.write_all(&(w as u16).to_le_bytes())?;
    file.write_all(&(h as u16).to_le_bytes())?;
    file.write_all(&[fps as u8])?;
    let write_frame = |file: &mut std::io::BufWriter<std::fs::File>, f: &arca_codec::EncodedFrame| -> Result<()> {
        file.write_all(&(f.data.len() as u32).to_le_bytes())?;
        file.write_all(&[f.keyframe as u8])?;
        file.write_all(&f.pts_100ns.to_le_bytes())?;
        file.write_all(&f.data)?;
        Ok(())
    };
    let start = Instant::now();
    let mut pacer = arca_codec::FramePacer::new(fps);
    let mut captured = 0u64;
    let (mut submitted, mut skipped_busy, mut encoded, mut keyframes, mut bytes) = (0u64, 0u64, 0u64, 0u64, 0u64);
    let mut enc_lat = Vec::new();
    let mut conv_lat = Vec::new();
    let mut first_nals = None;

    let deadline = start + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if let Some(frame) = cap.next_frame(Duration::from_millis(5))? {
            captured += 1;
            if pacer.accept(Instant::now()) {
                if enc.can_accept() {
                    let t0 = Instant::now();
                    let nv12 = conv.convert(&frame.texture, frame.width, frame.height)?;
                    conv_lat.push(t0.elapsed().as_secs_f64() * 1000.0);
                    let pts = (start.elapsed().as_nanos() / 100) as i64;
                    enc.encode(&nv12, pts)?;
                    submitted += 1;
                } else {
                    skipped_busy += 1;
                }
            }
        }
        while let Some(r) = enc.try_recv() {
            let f = r?;
            if first_nals.is_none() && codec == VideoCodec::H264 {
                first_nals = Some(h264_nal_types(&f.data));
            }
            encoded += 1;
            keyframes += f.keyframe as u64;
            bytes += f.data.len() as u64;
            enc_lat.push(f.encode_latency.as_secs_f64() * 1000.0);
            write_frame(&mut file, &f)?;
        }
    }
    // Recolhe o que ainda está no encoder.
    while let Some(r) = enc.recv_timeout(Duration::from_millis(200)) {
        let f = r?;
        encoded += 1;
        keyframes += f.keyframe as u64;
        bytes += f.data.len() as u64;
        enc_lat.push(f.encode_latency.as_secs_f64() * 1000.0);
        write_frame(&mut file, &f)?;
    }
    file.flush()?;
    let elapsed = start.elapsed().as_secs_f64();
    println!("--- {}", out.display());
    println!("fps da fonte (WGC)={:.1}", captured as f64 / elapsed);
    println!("frames submetidos={submitted} codificados={encoded} keyframes={keyframes} pulados(encoder ocupado)={skipped_busy}");
    println!("fps efetivo={:.1}  bitrate médio={:.0} kbps", encoded as f64 / elapsed, bytes as f64 * 8.0 / elapsed / 1000.0);
    println!(
        "latência conversão NV12: p50={:.2} ms p95={:.2} ms | encode: p50={:.2} ms p95={:.2} ms max={:.2} ms",
        pct(&mut conv_lat, 0.5),
        pct(&mut conv_lat, 0.95),
        pct(&mut enc_lat, 0.5),
        pct(&mut enc_lat, 0.95),
        pct(&mut enc_lat, 1.0)
    );
    if let Some(n) = first_nals {
        println!("NALs do 1º access unit: {n:?} (7=SPS 8=PPS 5=IDR)");
    }
    Ok(())
}
