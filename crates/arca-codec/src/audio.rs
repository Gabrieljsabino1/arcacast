//! Opus 48 kHz estéreo, frames de 20 ms, com FEC in-band e ocultação de perda (PLC).

use anyhow::{Context, Result};
use opus::{Application, Bitrate, Channels};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
pub const FRAME_SAMPLES: usize = 960;
pub const FRAME_LEN: usize = FRAME_SAMPLES * CHANNELS;
/// Maior pacote Opus possível para um frame (bem acima do que 128 kbps produz).
pub const MAX_PACKET: usize = 1275;

pub struct AudioEncoder {
    enc: opus::Encoder,
    out: Vec<u8>,
}

impl AudioEncoder {
    pub fn new(bitrate_bps: i32) -> Result<Self> {
        let mut enc = opus::Encoder::new(SAMPLE_RATE, Channels::Stereo, Application::Audio).context("opus encoder")?;
        enc.set_bitrate(Bitrate::Bits(bitrate_bps))?;
        enc.set_inband_fec(true)?;
        enc.set_packet_loss_perc(5)?;
        enc.set_complexity(10)?;
        Ok(Self { enc, out: vec![0u8; MAX_PACKET * 2] })
    }

    pub fn set_expected_loss(&mut self, percent: i32) -> Result<()> {
        self.enc.set_packet_loss_perc(percent.clamp(0, 50))?;
        Ok(())
    }

    /// Codifica exatamente um frame (FRAME_LEN amostras intercaladas).
    pub fn encode(&mut self, pcm: &[f32]) -> Result<&[u8]> {
        let n = self.enc.encode_float(pcm, &mut self.out)?;
        Ok(&self.out[..n])
    }
}

/// Decodifica pacotes em sequência, recuperando perdas com FEC (1 pacote) ou PLC.
pub struct AudioDecoder {
    dec: opus::Decoder,
    expected: Option<u32>,
    pcm: Vec<f32>,
    pub stats: DecoderStats,
}

#[derive(Debug, Default, Clone)]
pub struct DecoderStats {
    pub decoded: u64,
    pub recovered_fec: u64,
    pub concealed_plc: u64,
    pub late: u64,
}

impl AudioDecoder {
    pub fn new() -> Result<Self> {
        Ok(Self {
            dec: opus::Decoder::new(SAMPLE_RATE, Channels::Stereo)?,
            expected: None,
            pcm: vec![0.0; FRAME_LEN * 6],
            stats: DecoderStats::default(),
        })
    }

    /// Entrega o pacote `seq`; chama `out` com o PCM resultante (inclusive frames recuperados).
    pub fn push(&mut self, seq: u32, packet: &[u8], mut out: impl FnMut(&[f32])) -> Result<()> {
        let expected = self.expected.unwrap_or(seq);
        if seq < expected {
            self.stats.late += 1;
            return Ok(());
        }
        let missing = seq - expected;
        if missing > 0 {
            // Mais de 5 frames (100 ms) perdidos: não vale inventar áudio, só resincroniza.
            let conceal = missing.min(5);
            for i in 0..conceal {
                let last = i + 1 == conceal && missing == conceal;
                // FEC/PLC produzem tantas amostras quanto o buffer comporta: limita a 1 frame.
                let one = &mut self.pcm[..FRAME_LEN];
                let n = if last {
                    // O pacote atual carrega o anterior em FEC.
                    self.stats.recovered_fec += 1;
                    self.dec.decode_float(packet, one, true)?
                } else {
                    self.stats.concealed_plc += 1;
                    self.dec.decode_float(&[], one, false)?
                };
                out(&self.pcm[..n * CHANNELS]);
            }
        }
        let n = self.dec.decode_float(packet, &mut self.pcm, false)?;
        self.stats.decoded += 1;
        out(&self.pcm[..n * CHANNELS]);
        self.expected = Some(seq + 1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(frame: usize) -> Vec<f32> {
        (0..FRAME_SAMPLES)
            .flat_map(|i| {
                let t = (frame * FRAME_SAMPLES + i) as f32 / SAMPLE_RATE as f32;
                let v = (t * 440.0 * std::f32::consts::TAU).sin() * 0.3;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn roundtrip_with_loss_keeps_timeline() {
        let mut enc = AudioEncoder::new(128_000).unwrap();
        let mut dec = AudioDecoder::new().unwrap();
        let mut out_samples = 0usize;
        for f in 0..50u32 {
            let pkt = enc.encode(&tone(f as usize)).unwrap().to_vec();
            if f == 20 || f == 30 || f == 31 {
                continue; // perdidos
            }
            dec.push(f, &pkt, |pcm| out_samples += pcm.len()).unwrap();
        }
        // A linha do tempo não pode encolher: 50 frames de saída.
        assert_eq!(out_samples, 50 * FRAME_LEN);
        assert_eq!(dec.stats.recovered_fec, 2);
        assert_eq!(dec.stats.concealed_plc, 1);
    }

    #[test]
    fn packets_are_small() {
        let mut enc = AudioEncoder::new(128_000).unwrap();
        let mut total = 0;
        for f in 0..50 {
            total += enc.encode(&tone(f)).unwrap().len();
        }
        let kbps = total as f64 * 8.0 / 1.0 / 1000.0;
        assert!(kbps < 200.0, "{kbps} kbps");
    }
}
