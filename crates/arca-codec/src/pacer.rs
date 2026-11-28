//! Cadência de frames: limita a taxa média ao fps alvo sem descartar frames que chegam
//! levemente adiantados (jitter da captura).

use std::time::Instant;

pub struct FramePacer {
    fps: f64,
    credit: f64,
    last: Option<Instant>,
}

impl FramePacer {
    pub fn new(fps: u32) -> Self {
        Self { fps: fps as f64, credit: 1.0, last: None }
    }

    pub fn set_fps(&mut self, fps: u32) {
        self.fps = fps as f64;
    }

    /// Chamado a cada frame capturado; devolve se ele deve ser codificado.
    pub fn accept(&mut self, now: Instant) -> bool {
        if let Some(last) = self.last {
            self.credit = (self.credit + now.duration_since(last).as_secs_f64() * self.fps).min(2.0);
        }
        self.last = Some(now);
        // Aceita com 0.75 de crédito: tolera frames até ~25% adiantados; a média fica no fps alvo.
        if self.credit >= 0.75 {
            self.credit -= 1.0;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn run(source_hz: f64, jitter: f64, target: u32) -> usize {
        let mut p = FramePacer::new(target);
        let t0 = Instant::now();
        let mut accepted = 0;
        for i in 0..(source_hz as usize * 10) {
            let j = if i % 2 == 0 { jitter } else { -jitter };
            let t = t0 + Duration::from_secs_f64(i as f64 / source_hz + j / 1000.0);
            accepted += p.accept(t) as usize;
        }
        accepted
    }

    #[test]
    fn keeps_all_frames_of_matching_source_with_jitter() {
        let n = run(60.0, 3.0, 60);
        assert!(n >= 595, "aceitou {n} de 600");
    }

    #[test]
    fn caps_fast_source_to_target() {
        let n = run(144.0, 0.5, 60);
        assert!((590..=610).contains(&n), "aceitou {n}, esperado ~600");
    }

    #[test]
    fn halves_for_30fps_target() {
        let n = run(60.0, 1.0, 30);
        assert!((295..=305).contains(&n), "aceitou {n}, esperado ~300");
    }
}
