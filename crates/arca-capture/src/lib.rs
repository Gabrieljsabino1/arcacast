//! Captura nativa do ArcaCast no Windows: vídeo (WGC) e áudio por processo (WASAPI).
#![cfg(windows)]

pub mod audio;
pub mod com;
pub mod process;
pub mod video;
pub mod appinfo;
