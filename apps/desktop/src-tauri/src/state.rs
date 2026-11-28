//! Estado global do app: endpoint P2P, presença, salas multi-streamer, host e múltiplos espectadores.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use arca_capture::video::{CaptureTarget, Downscaler, D3D};
use arca_engine::{HostSession, ViewerSession};
use arca_net::media::{HostEvent, JoinRequest, MediaHost};
use arca_net::presence::{Presence, PresenceEvent};
use arca_net::room::{RoomClient, RoomHost, RoomHostEvent};
use arca_proto::{
    Codec, PeerProfile, PeerStatus, RoomSnapshot, RoomStreamInfo, ALPN_CTRL, ALPN_MEDIA, ALPN_ROOM,
};
use iroh::{Endpoint, EndpointId};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::store::Store;

pub struct ViewerEntry {
    pub generation: u64,
    pub session: ViewerSession,
    pub relay: Option<MediaHost>,
}

pub struct AppState {
    pub ep: Endpoint,
    /// Origem: quando eu transmito minha tela.
    pub media: MediaHost,
    /// Coordenador de sala quando eu crio/abro uma sala.
    pub room_host: RoomHost,
    /// Cliente conectado à sala de um amigo (quando entro na sala dele).
    pub room_client: Mutex<Option<RoomClient>>,
    /// Último snapshot conhecido da sala atual (seja nossa ou de um amigo).
    pub room_snap: Mutex<Option<RoomSnapshot>>,
    pub presence: Presence,
    pub hosting: AtomicBool,
    pub host_title: Mutex<String>,
    pub host_target: Mutex<Option<CaptureTarget>>,
    pub watch_gen: AtomicU64,
    pub host: Mutex<Option<HostSession>>,
    /// Até 2 sessões de espectador simultâneas (chave = EndpointId de quem transmite).
    pub viewers: Mutex<HashMap<EndpointId, ViewerEntry>>,
    pub store: Mutex<Store>,
    /// Codecs suportados pelo WebCodecs local (detectado no boot da UI).
    pub decoders: Mutex<Vec<Codec>>,
    /// Device D3D + Downscaler GPU reaproveitado para miniaturas.
    pub thumb_gpu: Mutex<Option<(D3D, Downscaler)>>,
    /// Ícones PNG (data URL) por caminho do executável.
    pub icons: Mutex<HashMap<String, Option<String>>>,
    /// A sala de um amigo em que entramos pediu senha (nossa transmissão nela só aceita membros).
    pub room_locked: AtomicBool,
    /// Pedidos de amizade recebidos nesta sessão (quem nos adicionou e ainda não está nos contatos).
    pub friend_requests: Mutex<Vec<FriendRequestEvent>>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ContactEvent {
    pub id: String,
    pub online: bool,
    pub live: Option<String>,
    pub room_code: Option<String>,
    pub viewers: u32,
    pub streams: u8,
    pub direct: bool,
}

#[derive(Serialize, Clone)]
pub struct FriendRequestEvent {
    pub id: String,
    pub code: String,
    pub nick: String,
    pub color: String,
}

impl AppState {
    pub async fn init(app: AppHandle) -> Result<Self> {
        let key = arca_net::identity::default_identity(std::env::var("ARCA_PROFILE").ok().as_deref())?;
        let ep = arca_net::bind(key, vec![ALPN_MEDIA.to_vec(), ALPN_CTRL.to_vec(), ALPN_ROOM.to_vec()]).await?;
        let store = Store::load();
        let profile = PeerProfile { nick: store.profile.nick.clone(), color: store.profile.color.clone() };
        let (presence, mut events) = Presence::new(ep.clone(), profile);
        let contact_ids: Vec<EndpointId> = store.contacts.iter().filter_map(|c| c.id.parse().ok()).collect();
        presence.set_contacts(contact_ids.clone());

        let (media, mut host_events) = MediaHost::new(ep.id(), true);
        media.set_contacts(contact_ids.clone());

        let (room_host, mut room_events) = RoomHost::new(ep.id(), store.profile.nick.clone(), store.profile.color.clone());
        room_host.set_contacts(contact_ids);

        // 1. Presença de contatos.
        let app2 = app.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(ev) = events.recv().await {
                match ev {
                    PresenceEvent::Changed { id, state } => {
                        if let (true, Some(st)) = (state.online, app2.try_state::<AppState>()) {
                            // Primeira conexão completa: o pedido de amizade foi aceito.
                            let mut store = st.store.lock().unwrap();
                            let key = id.to_string();
                            if let Some(c) = store.contacts.iter_mut().find(|c| c.id == key && !c.confirmed) {
                                c.confirmed = true;
                                let _ = store.save();
                            }
                        }
                        let (live, room_code, viewers, streams) = match state.status {
                            Some(PeerStatus::Live { room_id, title, viewers, streams }) => {
                                let rc = EndpointId::from_bytes(&room_id).ok().map(|rid| crate::code::encode(&rid));
                                (Some(title), rc, viewers, streams)
                            }
                            _ => (None, None, 0, 0),
                        };
                        let _ = app2.emit(
                            "contact",
                            ContactEvent {
                                id: id.to_string(),
                                online: state.online,
                                live,
                                room_code,
                                viewers,
                                streams,
                                direct: state.direct,
                            },
                        );
                    }
                    PresenceEvent::Unknown { id, profile } => {
                        // Ainda iniciando: quem nos adicionou redisca em alguns segundos.
                        let Some(st) = app2.try_state::<AppState>() else { continue };
                        let key = id.to_string();
                        let known = {
                            let store = st.store.lock().unwrap();
                            store.ignored.contains(&key) || store.contacts.iter().any(|c| c.id == key)
                        };
                        if known {
                            continue;
                        }
                        let req = FriendRequestEvent {
                            id: key.clone(),
                            code: crate::code::encode(&id),
                            nick: profile.nick,
                            color: profile.color,
                        };
                        // Quem nos adicionou redisca a cada ~20 s: só avisa a UI na primeira vez.
                        let is_new = {
                            let mut list = st.friend_requests.lock().unwrap();
                            match list.iter_mut().find(|r| r.id == key) {
                                Some(r) => {
                                    *r = req.clone();
                                    false
                                }
                                None => {
                                    list.push(req.clone());
                                    true
                                }
                            }
                        };
                        if is_new {
                            let _ = app2.emit("friend-request", req);
                        }
                    }
                }
            }
        });

        // 2. Eventos da nossa transmissão local (incluindo fallback automático para H.264!).
        let app3 = app.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(ev) = host_events.recv().await {
                match &ev {
                    HostEvent::CodecUnsupported { viewer_name, .. } => {
                        let st = app3.state::<AppState>();
                        let switched = st.host.lock().unwrap().as_ref().map(|h| h.fallback_to_h264()).unwrap_or(false);
                        if switched {
                            let _ = app3.emit(
                                "room",
                                serde_json::json!({
                                    "type": "codec-fallback",
                                    "name": viewer_name,
                                }),
                            );
                        }
                    }
                    HostEvent::ViewerJoined { name, .. } => {
                        let p = serde_json::json!({"type": "joined", "name": name});
                        let _ = app3.emit("room", p.clone());
                        let _ = app3.emit_to(crate::overlay::LABEL, "room", p);
                    }
                    HostEvent::ViewerLeft { name, .. } => {
                        let p = serde_json::json!({"type": "left", "name": name});
                        let _ = app3.emit("room", p.clone());
                        let _ = app3.emit_to(crate::overlay::LABEL, "room", p);
                    }
                    HostEvent::JoinRequest(r) => {
                        let p = serde_json::json!({"type": "request", "name": r.name});
                        let _ = app3.emit("room", p.clone());
                        let _ = app3.emit_to(crate::overlay::LABEL, "room", p);
                        crate::tray::set_pending(&app3, Some(&r.name));
                    }
                    HostEvent::JoinResolved { .. } => {
                        crate::tray::set_pending(&app3, None);
                    }
                    _ => {}
                }
            }
        });

        // 3. Eventos de quando nós somos o anfitrião da sala compartilhada (`RoomHost`).
        let app4 = app.clone();
        tauri::async_runtime::spawn(async move {
            while let Some(ev) = room_events.recv().await {
                let st = app4.state::<AppState>();
                match ev {
                    RoomHostEvent::Updated(snap) => {
                        let ids: Vec<EndpointId> = snap
                            .members
                            .iter()
                            .filter_map(|m| EndpointId::from_bytes(&m.id).ok())
                            .collect();
                        st.media.set_room_members(ids);
                        *st.room_snap.lock().unwrap() = Some(snap);
                        let _ = app4.emit("room-updated", ());
                    }
                    RoomHostEvent::MemberJoined { name, .. } => {
                        let p = serde_json::json!({"type": "joined", "name": name});
                        let _ = app4.emit("room", p.clone());
                        let _ = app4.emit_to(crate::overlay::LABEL, "room", p);
                    }
                    RoomHostEvent::MemberLeft { name, .. } => {
                        let p = serde_json::json!({"type": "left", "name": name});
                        let _ = app4.emit("room", p.clone());
                        let _ = app4.emit_to(crate::overlay::LABEL, "room", p);
                    }
                    RoomHostEvent::JoinRequest(r) => {
                        let p = serde_json::json!({"type": "request", "name": r.name});
                        let _ = app4.emit("room", p.clone());
                        let _ = app4.emit_to(crate::overlay::LABEL, "room", p);
                        let _ = app4.emit("room-updated", ());
                        crate::tray::set_pending(&app4, Some(&r.name));
                    }
                    RoomHostEvent::JoinResolved { .. } => {
                        let _ = app4.emit("room-updated", ());
                        crate::tray::set_pending(&app4, None);
                    }
                }
            }
        });

        Ok(Self {
            ep,
            media,
            room_host,
            room_client: Mutex::new(None),
            room_snap: Mutex::new(None),
            presence,
            hosting: AtomicBool::new(false),
            host_title: Mutex::new(String::new()),
            host_target: Mutex::new(None),
            watch_gen: AtomicU64::new(0),
            host: Mutex::new(None),
            viewers: Mutex::new(HashMap::new()),
            store: Mutex::new(store),
            decoders: Mutex::new(vec![Codec::H264, Codec::Hevc, Codec::Av1]),
            thumb_gpu: Mutex::new(None),
            icons: Mutex::new(HashMap::new()),
            friend_requests: Mutex::new(Vec::new()),
            room_locked: AtomicBool::new(false),
        })
    }

    pub fn relay_for(&self, origin: &EndpointId) -> Option<MediaHost> {
        self.viewers.lock().unwrap().get(origin).and_then(|e| e.relay.clone())
    }

    /// Combina pedidos pendentes da sala compartilhada e da transmissão direta (sem duplicatas).
    pub fn all_pending_requests(&self) -> Vec<JoinRequest> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for r in self.room_host.pending_requests().into_iter().chain(self.media.pending_requests()) {
            if seen.insert(r.id) {
                out.push(r);
            }
        }
        out
    }

    /// Monta o descritor da nossa transmissão ativa para publicar na sala compartilhada.
    pub fn build_my_stream_info(&self) -> Option<RoomStreamInfo> {
        if !self.hosting.load(Ordering::Acquire) {
            return None;
        }
        let guard = self.host.lock().unwrap();
        let h = guard.as_ref()?;
        let v = h.current_video_info()?;
        let profile = self.store.lock().unwrap().profile.clone();
        Some(RoomStreamInfo {
            streamer_id: *self.ep.id().as_bytes(),
            streamer_name: profile.nick,
            streamer_color: profile.color,
            title: self.host_title.lock().unwrap().clone(),
            codec: v.codec,
            width: v.width,
            height: v.height,
            fps: v.fps,
            has_audio: h.has_audio(),
            viewers: self.media.total_member_count() as u32,
        })
    }

    /// Sincroniza nossa transmissão local com a sala em que estamos (anfitrião ou participante).
    pub fn sync_my_stream_to_room(&self) {
        let info = self.build_my_stream_info();
        if self.room_host.is_open() {
            let _ = self.room_host.set_owner_stream(info);
        } else if let Some(client) = self.room_client.lock().unwrap().as_ref() {
            let _ = client.set_stream(info);
        }
    }
}

/// Roteador de conexões recebidas (Mídia, Sala e Presença) + sincronização periódica de status.
pub fn spawn_background(app: AppHandle) {
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        let ep = a.state::<AppState>().ep.clone();
        while let Some(incoming) = ep.accept().await {
            let a = a.clone();
            tauri::async_runtime::spawn(async move {
                let Ok(conn) = incoming.await else { return };
                let state = a.state::<AppState>();
                let alpn = conn.alpn().to_vec();
                if alpn.as_slice() == ALPN_MEDIA {
                    let Ok(inc) = arca_net::media::accept_hello(conn).await else { return };
                    if inc.origin == state.ep.id() && state.hosting.load(Ordering::Acquire) {
                        let media = state.media.clone();
                        let _ = media.handle_incoming(inc).await;
                    } else if let Some(relay) = state.relay_for(&inc.origin) {
                        let _ = relay.handle_incoming(inc).await;
                    } else {
                        inc.conn.close(6u32.into(), b"essa pessoa nao esta transmitindo agora");
                    }
                } else if alpn.as_slice() == ALPN_ROOM {
                    let rh = state.room_host.clone();
                    let _ = rh.handle_connection(conn).await;
                } else if alpn.as_slice() == ALPN_CTRL {
                    let presence = state.presence.clone();
                    let _ = presence.handle_incoming(conn).await;
                } else {
                    conn.close(5u32.into(), b"versao incompativel - atualize o ArcaCast");
                }
            });
        }
    });

    tauri::async_runtime::spawn(async move {
        let mut last = None;
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let state = app.state::<AppState>();

            // Mantém contagem de espectadores da nossa transmissão atualizada na sala.
            if state.hosting.load(Ordering::Acquire) {
                state.sync_my_stream_to_room();
            }

            // Limpa sessões de espectador já finalizadas.
            state.viewers.lock().unwrap().retain(|_, e| !e.session.is_finished());

            // Calcula nosso PeerStatus visível para os contatos!
            let status = if let Some(snap) = state.room_snap.lock().unwrap().clone() {
                let streams = snap.streams.len() as u8;
                let title = if let Some(first) = snap.streams.first() {
                    if snap.streams.len() > 1 {
                        format!("{} (+1 tela)", first.title)
                    } else {
                        first.title.clone()
                    }
                } else {
                    format!("Sala de {}", snap.owner_name)
                };
                PeerStatus::Live {
                    room_id: snap.room_id,
                    title,
                    viewers: snap.members.len() as u32,
                    streams,
                }
            } else if state.hosting.load(Ordering::Acquire) {
                let title = state.host_title.lock().unwrap().clone();
                PeerStatus::Live {
                    room_id: *state.ep.id().as_bytes(),
                    title,
                    viewers: state.media.total_member_count() as u32,
                    streams: 1,
                }
            } else {
                PeerStatus::Online
            };

            if last.as_ref() != Some(&status) {
                state.presence.set_status(status.clone());
                last = Some(status);
            }
        }
    });
}
