//! `arca`: ferramenta headless para testar cada parte do ArcaCast sem a UI.

mod audio_cmd;
mod net_cmd;
mod stream_cmd;
mod video_cmd;
mod wav;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "arca", about = "ArcaCast — ferramentas de teste")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Áudio por processo
    Audio {
        #[command(subcommand)]
        cmd: audio_cmd::AudioCmd,
    },
    /// Captura de tela e encode
    Video {
        #[command(subcommand)]
        cmd: video_cmd::VideoCmd,
    },
    /// Rede P2P (iroh)
    Net {
        #[command(subcommand)]
        cmd: net_cmd::NetCmd,
    },
    /// Transmissão completa (host / espectador)
    Stream {
        #[command(subcommand)]
        cmd: stream_cmd::StreamCmd,
    },
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    match Cli::parse().cmd {
        Cmd::Audio { cmd } => audio_cmd::run(cmd),
        Cmd::Video { cmd } => video_cmd::run(cmd),
        Cmd::Net { cmd } => net_cmd::run(cmd),
        Cmd::Stream { cmd } => stream_cmd::run(cmd),
    }
}
