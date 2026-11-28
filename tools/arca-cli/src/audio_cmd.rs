use std::path::PathBuf;
use std::time::Duration;

use anyhow::{bail, Result};
use arca_capture::audio::{list_audio_apps, AudioMixer, LoopbackMode, ProcessLoopback, SourceBuffer, CHANNELS, SAMPLE_RATE};
use clap::Subcommand;

use crate::wav::WavWriter;

#[derive(Subcommand)]
pub enum AudioCmd {
    /// Lista os apps que têm sessão de áudio agora
    List,
    /// Grava o áudio de um ou mais apps (por nome ou PID) em WAV
    Record {
        /// Apps a capturar: nome do executável (ex.: chrome) ou PID. Repetível.
        #[arg(short, long = "app", required = true)]
        apps: Vec<String>,
        /// Captura tudo EXCETO o app informado (aceita um único app)
        #[arg(long)]
        exclude: bool,
        #[arg(short, long, default_value_t = 5)]
        secs: u64,
        #[arg(short, long, default_value = "capture.wav")]
        out: PathBuf,
    },
    /// Mede a energia (dBFS) de frequências específicas num WAV float32 gravado pelo `record`
    Analyze {
        file: PathBuf,
        #[arg(short, long = "freq", required = true)]
        freqs: Vec<f64>,
    },
}

pub fn run(cmd: AudioCmd) -> Result<()> {
    match cmd {
        AudioCmd::List => {
            let apps = list_audio_apps()?;
            if apps.is_empty() {
                println!("nenhum app com sessão de áudio");
            }
            for a in apps {
                println!(
                    "{:>7}  {:<28} {}  pico={:.3}  sessões={:?}",
                    a.root_pid,
                    a.name,
                    if a.active { "TOCANDO" } else { "parado " },
                    a.peak,
                    a.session_pids
                );
            }
            Ok(())
        }
        AudioCmd::Record { apps, exclude, secs, out } => record(apps, exclude, secs, out),
        AudioCmd::Analyze { file, freqs } => analyze(file, freqs),
    }
}

/// Goertzel sobre o canal esquerdo: amplitude de cada frequência em dBFS.
fn analyze(file: PathBuf, freqs: Vec<f64>) -> Result<()> {
    let bytes = std::fs::read(&file)?;
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" {
        bail!("não é um WAV");
    }
    let rate = u32::from_le_bytes(bytes[24..28].try_into()?) as f64;
    let ch = u16::from_le_bytes(bytes[22..24].try_into()?) as usize;
    let left: Vec<f64> = bytes[44..]
        .chunks_exact(4 * ch)
        .map(|c| f32::from_le_bytes(c[0..4].try_into().unwrap()) as f64)
        .collect();
    let n = left.len().max(1) as f64;
    for f in freqs {
        let w = 2.0 * std::f64::consts::PI * f / rate;
        let coeff = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for &x in &left {
            let s0 = x + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
        let amp = 2.0 * power.max(0.0).sqrt() / n;
        let db = if amp > 0.0 { 20.0 * amp.log10() } else { f64::NEG_INFINITY };
        println!("{f:>8.1} Hz  amplitude={amp:.5}  ({db:.1} dBFS)");
    }
    Ok(())
}

fn resolve(spec: &str) -> Result<(u32, String)> {
    if let Ok(pid) = spec.parse::<u32>() {
        return Ok((pid, format!("pid {pid}")));
    }
    let needle = spec.trim_end_matches(".exe").to_lowercase();
    let apps = list_audio_apps()?;
    match apps.into_iter().find(|a| a.name.to_lowercase() == needle) {
        Some(a) => Ok((a.root_pid, a.name)),
        None => bail!("app '{spec}' não tem sessão de áudio agora (veja `arca audio list`)"),
    }
}

fn record(apps: Vec<String>, exclude: bool, secs: u64, out: PathBuf) -> Result<()> {
    if exclude && apps.len() != 1 {
        bail!("--exclude aceita exatamente um app");
    }
    let mode = if exclude { LoopbackMode::Exclude } else { LoopbackMode::Include };
    let mut sources = Vec::new();
    let mut captures = Vec::new();
    for spec in &apps {
        let (pid, name) = resolve(spec)?;
        let buf = SourceBuffer::new(name.clone());
        captures.push(ProcessLoopback::start(pid, mode, buf.clone())?);
        println!("capturando {name} (pid {pid}, modo {mode:?})");
        sources.push(buf);
    }

    let mut wav = WavWriter::create(&out, SAMPLE_RATE, CHANNELS as u16)?;
    let total_frames = Duration::from_secs(secs).as_millis() as u64 / 20;
    let mut sum_sq = 0.0f64;
    let mut count = 0u64;
    let mut peak = 0.0f32;
    let mixer = AudioMixer::new(sources);
    let mut err = None;
    mixer.run(|f| {
        for &s in f.samples {
            sum_sq += (s as f64) * (s as f64);
            peak = peak.max(s.abs());
        }
        count += f.samples.len() as u64;
        if let Err(e) = wav.write(f.samples) {
            err = Some(e);
            return false;
        }
        f.index + 1 < total_frames
    });
    drop(captures);
    if let Some(e) = err {
        return Err(e);
    }
    wav.finish()?;
    let rms = (sum_sq / count.max(1) as f64).sqrt();
    let db = if rms > 0.0 { 20.0 * rms.log10() } else { f64::NEG_INFINITY };
    println!("gravado {} ({secs}s)  rms={rms:.5} ({db:.1} dBFS)  pico={peak:.3}", out.display());
    Ok(())
}
