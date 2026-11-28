//! Log em arquivo: `%APPDATA%\ArcaCast\logs\arcacast.log` (um por perfil `ARCA_PROFILE`).
//!
//! A versão instalada não tem console, então sem isto os avisos do motor (encoder travando, erro de
//! captura, conexão caindo) se perdiam e cada problema de um amigo virava adivinhação. O arquivo gira
//! em 4 MB (guarda o anterior como `.1.log`) e o "Copiar diagnóstico" de Ajustes lê o final dele.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

const MAX_BYTES: u64 = 4 * 1024 * 1024;

pub fn log_dir() -> PathBuf {
    arca_net::identity::data_dir().join("logs")
}

pub fn log_path() -> PathBuf {
    let name = match std::env::var("ARCA_PROFILE") {
        Ok(p) if !p.is_empty() => format!("arcacast-{p}.log"),
        _ => "arcacast.log".into(),
    };
    log_dir().join(name)
}

struct Rotating {
    path: PathBuf,
    file: Option<File>,
    written: u64,
}

impl Rotating {
    fn open(&mut self) {
        let _ = std::fs::create_dir_all(log_dir());
        self.file = OpenOptions::new().create(true).append(true).open(&self.path).ok();
        self.written = self.file.as_ref().and_then(|f| f.metadata().ok()).map(|m| m.len()).unwrap_or(0);
    }

    fn rotate(&mut self) {
        self.file = None;
        let old = self.path.with_extension("1.log");
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::rename(&self.path, &old);
        self.open();
    }
}

static FILE: OnceLock<Mutex<Rotating>> = OnceLock::new();

struct FileWriter;

impl Write for FileWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(m) = FILE.get() else { return Ok(buf.len()) };
        let mut r = m.lock().unwrap_or_else(|e| e.into_inner());
        if r.written + buf.len() as u64 > MAX_BYTES {
            r.rotate();
        }
        if let Some(f) = r.file.as_mut() {
            f.write_all(buf)?;
        }
        r.written += buf.len() as u64;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(m) = FILE.get() {
            if let Some(f) = m.lock().unwrap_or_else(|e| e.into_inner()).file.as_mut() {
                f.flush()?;
            }
        }
        Ok(())
    }
}

struct MakeFile;

impl<'a> MakeWriter<'a> for MakeFile {
    type Writer = FileWriter;
    fn make_writer(&'a self) -> FileWriter {
        FileWriter
    }
}

/// Liga o log no console (modo dev) e no arquivo. Pânicos também vão para o arquivo.
pub fn init() {
    let mut r = Rotating { path: log_path(), file: None, written: 0 };
    r.open();
    let _ = FILE.set(Mutex::new(r));

    let filter = || EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,iroh=warn,noq=warn".into());
    let _ = tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_filter(filter()))
        .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(MakeFile).with_filter(filter()))
        .try_init();

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("PÂNICO: {info}");
        default_hook(info);
    }));
    tracing::info!(
        "ArcaCast {} iniciando · Windows {} · perfil {:?}",
        env!("CARGO_PKG_VERSION"),
        windows_version(),
        std::env::var("ARCA_PROFILE").ok()
    );
}

/// Últimas `max_lines` linhas do log atual.
pub fn tail(max_lines: usize) -> String {
    let text = std::fs::read(log_path()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(max_lines)..].join("\n")
}

/// Versão do Windows (build), pelo comando `ver`.
pub fn windows_version() -> String {
    let out = std::process::Command::new("cmd")
        .args(["/C", "ver"])
        .creation_flags_no_window()
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    // Saída do `ver` vem na página de código do console ("[versão 10.0.x]"): fica só o número.
    let start = out.find(|c: char| c.is_ascii_digit());
    let end = out.rfind(|c: char| c.is_ascii_digit());
    match (start, end) {
        (Some(a), Some(b)) if a <= b => out[a..=b].to_string(),
        _ => out,
    }
}

trait NoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}

impl NoWindow for std::process::Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: não pisca um console na tela.
        self.creation_flags(0x0800_0000)
    }
}
