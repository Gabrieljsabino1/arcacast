//! Codecs do ArcaCast: encoder de vídeo por hardware (Media Foundation), Opus e utilitários de bitstream.
#![cfg(windows)]

pub mod audio;
pub mod bitstream;
pub mod pacer;
pub mod video;

pub use pacer::FramePacer;
pub use video::{list_encoders, EncodedFrame, EncoderConfig, EncoderInfo, HwEncoder, VideoCodec};
