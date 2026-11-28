//! Sessão de espectador: recebe mídia, toca o áudio localmente e entrega o vídeo a um `VideoSink`.
//! Suporta troca instantânea de camada (`ORIGINAL` <-> `480p`), redirecionamento dinâmico anti-CGNAT
//! e medição real de jitter/quadros atrasados (`late_frames`) para o ABR do host.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use arca_capture::audio::{AudioPlayer, SourceBuffer};
use arca_codec::audio::AudioDecoder;
use arca_net::media::{now_us, JoinOptions, MediaEvent, MediaHost, MediaViewer, VideoPacket};
use arca_proto::{Codec, Control, Member, VideoHeader, LAYER_ECONOMY};
use bytes::Bytes;
use iroh::{Endpoint, EndpointId};
use tokio::task::JoinHandle;

/// Recebe cada quadro de vídeo (na ordem) e os eventos da sessão.
pub trait VideoSink: Send + 'static {
    fn info(&mut self, info: &Control);
    fn frame(&mut self, header: &VideoHeader, data: &Bytes);
    fn ended(&mut self, reason: &str);
    fn pending(&mut self) {}
    fn roster(&mut self, _members: &[Member]) {}
}

#[derive(Debug, Clone, Default)]
pub struct ViewerStats {
    pub connected: bool,
    pub direct: bool,
    pub relay_blocked: bool,
    pub rtt_ms: f32,
    pub fps: f32,
    pub kbps: u32,
    pub video_latency_ms: f32,
    pub audio_latency_ms: f32,
    pub audio_buffer_ms: f32,
    pub audio_lost: u64,
    pub audio_recovered: u64,
    pub info: Option<Control>,
    pub ended: Option<String>,
    pub via_relay: bool,
    pub relaying_to: u32,
    pub layer: u8,
    /// O host rebaixou este espectador para 480p automaticamente (conexão não aguentava a original).
    pub auto_economy: bool,
}

pub struct ViewerSession {
    task: JoinHandle<()>,
    viewer: Arc<Mutex<Arc<MediaViewer>>>,
    via_relay: Arc<AtomicBool>,
    layer: Arc<AtomicU8>,
    auto_layer: Arc<AtomicBool>,
    stats: Arc<Mutex<ViewerStats>>,
    playback: Arc<SourceBuffer>,
    _player: Option<AudioPlayer>,
}

#[derive(Clone)]
pub struct WatchOptions {
    pub name: String,
    pub color: String,
    pub layer: u8,
    pub decoders: Vec<Codec>,
}

impl ViewerSession {
    pub async fn start(
        ep: &Endpoint,
        host: EndpointId,
        opts: WatchOptions,
        mut sink: impl VideoSink,
        relay: Option<MediaHost>,
    ) -> Result<Self> {
        let slots = if opts.layer == 0 { relay.as_ref().map(|r| r.max_direct().min(8) as u8).unwrap_or(0) } else { 0 };
        let relay = if slots > 0 { relay } else { None };
        let decoders = if opts.decoders.is_empty() {
            vec![Codec::H264, Codec::Hevc, Codec::Av1]
        } else {
            opts.decoders
        };
        let join = JoinOptions {
            name: opts.name,
            color: opts.color,
            decoders,
            relay_slots: slots,
            layer: opts.layer,
        };
        let (initial_viewer, mut rx, upstream) = {
            let mut on_pending = || sink.pending();
            MediaViewer::connect(ep, host, Vec::new(), join.clone(), &mut on_pending).await?
        };
        let is_via_relay = upstream != host;
        let via_relay = Arc::new(AtomicBool::new(is_via_relay));
        let layer_state = Arc::new(AtomicU8::new(opts.layer));
        let auto_layer = Arc::new(AtomicBool::new(false));
        let auto2 = auto_layer.clone();
        let viewer_holder = Arc::new(Mutex::new(Arc::new(initial_viewer)));

        let playback = SourceBuffer::new("playback");
        let player = match AudioPlayer::start(playback.clone()) {
            Ok(p) => Some(p),
            Err(e) => {
                tracing::warn!("sem saída de áudio: {e:#}");
                None
            }
        };
        let stats = Arc::new(Mutex::new(ViewerStats {
            connected: true,
            via_relay: is_via_relay,
            layer: opts.layer,
            ..Default::default()
        }));
        let (stats2, playback2, holder2, via2, layer2, ep2) = (
            stats.clone(),
            playback.clone(),
            viewer_holder.clone(),
            via_relay.clone(),
            layer_state.clone(),
            ep.clone(),
        );

        let task = tokio::spawn(async move {
            let mut decoder = match AudioDecoder::new() {
                Ok(d) => d,
                Err(e) => {
                    tracing::error!("decoder opus: {e:#}");
                    return;
                }
            };
            let mut window = Instant::now();
            let (mut frames, mut bytes, mut lat_sum, mut lat_n, mut alat_sum, mut alat_n, mut late_frames) =
                (0u32, 0u64, 0f64, 0u32, 0f64, 0u32, 0u32);
            let mut min_offset_ms: Option<f64> = None;
            let mut report = tokio::time::interval(Duration::from_secs(1));
            let mut relay_tick = tokio::time::interval(Duration::from_millis(200));

            loop {
                tokio::select! {
                    ev = rx.recv() => {
                        let Some(ev) = ev else { break };
                        match ev {
                            MediaEvent::Info(info) => {
                                if let Some(r) = &relay { r.set_info(0, info.clone()); }
                                sink.info(&info);
                                stats2.lock().unwrap().info = Some(info);
                            }
                            MediaEvent::Roster(roster) => {
                                if let Control::Roster { members, .. } = &roster { sink.roster(members); }
                                if let Some(r) = &relay { r.set_upstream_roster(roster); }
                            }
                            MediaEvent::Redirect(candidates) => {
                                // Redirecionamento dinâmico (ex.: ponte P2P anti-CGNAT entrou na sala): migra sem fechar a sessão!
                                let mut cur_join = join.clone();
                                cur_join.layer = layer2.load(Ordering::Relaxed);
                                let mut noop = || {};
                                match MediaViewer::connect(&ep2, host, candidates, cur_join, &mut noop).await {
                                    Ok((new_v, new_rx, new_up)) => {
                                        let old = std::mem::replace(&mut *holder2.lock().unwrap(), Arc::new(new_v));
                                        old.close();
                                        rx = new_rx;
                                        via2.store(new_up != host, Ordering::Release);
                                        min_offset_ms = None;
                                        continue;
                                    }
                                    Err(e) => {
                                        let reason = format!("{e:#}");
                                        sink.ended(&reason);
                                        let mut s = stats2.lock().unwrap();
                                        s.ended = Some(reason);
                                        s.connected = false;
                                        break;
                                    }
                                }
                            }
                            MediaEvent::Video { header, data } => {
                                frames += 1;
                                bytes += data.len() as u64;
                                let off_ms = (now_us() - header.pts_us) as f64 / 1000.0;
                                lat_sum += off_ms;
                                lat_n += 1;
                                let base = min_offset_ms.get_or_insert(off_ms);
                                if off_ms < *base {
                                    *base = off_ms;
                                } else if off_ms - *base > 110.0 {
                                    late_frames += 1;
                                }
                                if let Some(r) = &relay {
                                    if r.viewer_count() > 0 && header.layer == 0 {
                                        r.send_video(&VideoPacket::new(header, &data));
                                    }
                                }
                                sink.frame(&header, &data);
                            }
                            MediaEvent::Audio { header, data } => {
                                bytes += data.len() as u64;
                                alat_sum += (now_us() - header.pts_us) as f64 / 1000.0;
                                alat_n += 1;
                                if let Some(r) = &relay { r.send_audio(header, &data); }
                                let _ = decoder.push(header.seq, &data, |pcm| playback2.push(pcm));
                            }
                            MediaEvent::LayerChanged { layer, auto } => {
                                layer2.store(layer, Ordering::Release);
                                auto2.store(auto && layer == LAYER_ECONOMY, Ordering::Release);
                                tracing::info!("host trocou nossa camada para {layer} (auto={auto})");
                            }
                            MediaEvent::Ended(reason) => {
                                if let Some(r) = &relay { r.end("repassador saiu"); }
                                sink.ended(&reason);
                                let mut s = stats2.lock().unwrap();
                                s.ended = Some(reason);
                                s.connected = false;
                                break;
                            }
                        }
                    }
                    _ = relay_tick.tick() => {
                        if let Some(r) = &relay {
                            if r.take_keyframe_request(0) && r.viewer_count() > 0 {
                                holder2.lock().unwrap().request_keyframe();
                            }
                        }
                    }
                    _ = report.tick() => {
                        let el = window.elapsed().as_secs_f64().max(0.001);
                        let v_arc = holder2.lock().unwrap().clone();
                        let mut s = stats2.lock().unwrap();
                        s.fps = (frames as f64 / el) as f32;
                        s.kbps = (bytes as f64 * 8.0 / el / 1000.0) as u32;
                        if lat_n > 0 { s.video_latency_ms = (lat_sum / lat_n as f64) as f32; }
                        if alat_n > 0 { s.audio_latency_ms = (alat_sum / alat_n as f64) as f32; }
                        s.audio_buffer_ms = playback2.buffered() as f32 / 96.0;
                        s.audio_lost = decoder.stats.concealed_plc + decoder.stats.recovered_fec;
                        s.audio_recovered = decoder.stats.recovered_fec;
                        s.direct = v_arc.is_direct();
                        s.relay_blocked = v_arc.is_relay_blocked();
                        s.rtt_ms = v_arc.rtt_ms() as f32;
                        s.via_relay = via2.load(Ordering::Acquire);
                        s.layer = layer2.load(Ordering::Relaxed);
                        s.auto_economy = auto2.load(Ordering::Relaxed);
                        s.relaying_to = relay.as_ref().map(|r| r.viewer_count() as u32).unwrap_or(0);
                        let _ = v_arc.send(Control::ReceiverReport {
                            received_kbps: s.kbps,
                            video_frames: frames,
                            late_frames,
                            audio_lost: s.audio_lost as u32,
                            audio_recv: decoder.stats.decoded as u32,
                        });
                        if let Some(r) = &relay {
                            let _ = v_arc.send(Control::Subtree { members: r.subtree() });
                        }
                        drop(s);
                        window = Instant::now();
                        (frames, bytes, lat_sum, lat_n, alat_sum, alat_n, late_frames) = (0, 0, 0.0, 0, 0.0, 0, 0);
                    }
                }
            }
        });
        Ok(Self { task, viewer: viewer_holder, via_relay, layer: layer_state, auto_layer, stats, playback, _player: player })
    }

    pub fn stats(&self) -> ViewerStats {
        self.stats.lock().unwrap().clone()
    }

    /// Tenta trocar a camada (`ORIGINAL` <-> `480p`) ao vivo na conexão atual.
    /// Devolve `false` apenas se estivermos conectados num repassador e pedirmos `LAYER_ECONOMY` (que fica direto na origem).
    pub fn set_layer(&self, layer: u8) -> bool {
        if self.via_relay.load(Ordering::Acquire) && layer == LAYER_ECONOMY {
            return false;
        }
        self.layer.store(layer, Ordering::Release);
        self.auto_layer.store(false, Ordering::Release);
        self.viewer.lock().unwrap().set_layer(layer).is_ok()
    }

    pub fn request_keyframe(&self) {
        self.viewer.lock().unwrap().request_keyframe();
    }

    pub fn set_volume(&self, v: f32) {
        self.playback.set_gain(v);
    }

    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }
}

impl Drop for ViewerSession {
    fn drop(&mut self) {
        self.viewer.lock().unwrap().close();
        self.task.abort();
    }
}
