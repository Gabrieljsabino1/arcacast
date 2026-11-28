//! Presença sem servidor: cada contato mantém uma conexão de controle leve.
//!
//! - Ao abrir, discamos para todos os contatos; quem estiver online fica sabendo na hora.
//! - Os dois lados podem discar; vale "online" enquanto houver qualquer conexão viva.
//! - Conexões de quem não é contato viram um evento `Unknown` (pedido de amizade) e são fechadas com
//!   o motivo `NOT_CONTACT`. Quem discou fica sabendo que o pedido chegou e está aguardando resposta
//!   (`PeerState::awaiting`); quando o outro aceita (adiciona de volta), a conexão seguinte vinga.
//! - Mudanças de status (online / ao vivo) são enviadas a todos os contatos conectados.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{bail, Result};
use arca_proto::{Peer, PeerProfile, PeerStatus, ALPN_CTRL, MAX_CONTROL, PROTOCOL_VERSION};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointId};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

#[derive(Debug, Clone)]
pub enum PresenceEvent {
    /// Estado de um contato mudou (online/offline/perfil/status).
    Changed { id: EndpointId, state: PeerState },
    /// Alguém que não é contato se conectou (provavelmente nos adicionou).
    Unknown { id: EndpointId, profile: PeerProfile },
}

#[derive(Debug, Clone, Default)]
pub struct PeerState {
    pub online: bool,
    pub direct: bool,
    pub profile: Option<PeerProfile>,
    pub status: Option<PeerStatus>,
    /// Está online, mas ainda não nos adicionou: nosso pedido de amizade aguarda resposta.
    pub awaiting: bool,
}

/// Motivo de fechamento quando quem discou não está nos nossos contatos.
const NOT_CONTACT: &[u8] = b"not a contact";

fn closed_as_not_contact(e: &iroh::endpoint::ConnectionError) -> bool {
    matches!(e, iroh::endpoint::ConnectionError::ApplicationClosed(c) if c.reason.as_ref() == NOT_CONTACT)
}

struct Inner {
    ep: Endpoint,
    me: Mutex<(PeerProfile, PeerStatus)>,
    contacts: Mutex<HashSet<EndpointId>>,
    peers: Mutex<HashMap<EndpointId, PeerState>>,
    /// Quantas conexões vivas por contato.
    live: Mutex<HashMap<EndpointId, usize>>,
    dialers: Mutex<HashMap<EndpointId, JoinHandle<()>>>,
    /// Mensagens de saída para todas as conexões abertas.
    outbound: broadcast::Sender<Peer>,
    events: mpsc::UnboundedSender<PresenceEvent>,
    /// Runtime onde as tarefas de discagem rodam (set_contacts pode ser chamado de fora dele).
    rt: tokio::runtime::Handle,
}

#[derive(Clone)]
pub struct Presence {
    inner: Arc<Inner>,
}

async fn read_msg(recv: &mut RecvStream) -> Result<Peer> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_CONTROL {
        bail!("mensagem grande demais");
    }
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body).await?;
    Peer::decode(&body)
}

async fn write_msg(send: &mut SendStream, m: &Peer) -> Result<()> {
    send.write_all(&m.encode()?).await?;
    Ok(())
}

impl Presence {
    /// Precisa ser chamado dentro de um runtime tokio.
    pub fn new(ep: Endpoint, profile: PeerProfile) -> (Self, mpsc::UnboundedReceiver<PresenceEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let (outbound, _) = broadcast::channel(32);
        let inner = Arc::new(Inner {
            ep,
            me: Mutex::new((profile, PeerStatus::Online)),
            contacts: Mutex::new(HashSet::new()),
            peers: Mutex::new(HashMap::new()),
            live: Mutex::new(HashMap::new()),
            dialers: Mutex::new(HashMap::new()),
            outbound,
            events: tx,
            rt: tokio::runtime::Handle::current(),
        });
        (Self { inner }, rx)
    }

    pub fn snapshot(&self) -> HashMap<EndpointId, PeerState> {
        self.inner.peers.lock().unwrap().clone()
    }

    pub fn set_profile(&self, profile: PeerProfile) {
        self.inner.me.lock().unwrap().0 = profile.clone();
        let _ = self.inner.outbound.send(Peer::Profile(profile));
    }

    pub fn set_status(&self, status: PeerStatus) {
        let changed = {
            let mut me = self.inner.me.lock().unwrap();
            let changed = me.1 != status;
            me.1 = status.clone();
            changed
        };
        if changed {
            let _ = self.inner.outbound.send(Peer::Status(status));
        }
    }

    /// Define a lista de contatos; disca para os novos e para de discar para os removidos.
    pub fn set_contacts(&self, ids: impl IntoIterator<Item = EndpointId>) {
        let new: HashSet<_> = ids.into_iter().filter(|id| *id != self.inner.ep.id()).collect();
        let mut dialers = self.inner.dialers.lock().unwrap();
        dialers.retain(|id, h| {
            let keep = new.contains(id);
            if !keep {
                h.abort();
            }
            keep
        });
        for id in &new {
            if !dialers.contains_key(id) {
                let me = self.clone();
                let id = *id;
                dialers.insert(id, self.inner.rt.spawn(async move { me.dial_loop(id).await }));
            }
        }
        self.inner.peers.lock().unwrap().retain(|id, _| new.contains(id));
        *self.inner.contacts.lock().unwrap() = new;
    }

    async fn dial_loop(self, id: EndpointId) {
        let mut backoff = Duration::from_secs(3);
        loop {
            match tokio::time::timeout(Duration::from_secs(20), self.inner.ep.connect(id, ALPN_CTRL)).await {
                Ok(Ok(conn)) => {
                    backoff = Duration::from_secs(3);
                    if let Err(e) = self.run_conn(conn, true).await {
                        tracing::debug!(peer = %id.fmt_short(), "presença: {e:#}");
                    }
                }
                Ok(Err(e)) => tracing::debug!(peer = %id.fmt_short(), "presença: sem conexão: {e:#}"),
                Err(_) => tracing::debug!(peer = %id.fmt_short(), "presença: timeout"),
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(Duration::from_secs(20));
        }
    }

    /// Atende uma conexão de presença recebida.
    pub async fn handle_incoming(&self, conn: Connection) -> Result<()> {
        self.run_conn(conn, false).await
    }

    async fn run_conn(&self, conn: Connection, outgoing: bool) -> Result<()> {
        let id = conn.remote_id();
        let (mut send, mut recv) = if outgoing { conn.open_bi().await? } else { conn.accept_bi().await? };
        let (profile, status) = self.inner.me.lock().unwrap().clone();
        write_msg(&mut send, &Peer::Hello { version: PROTOCOL_VERSION, profile, status }).await?;
        let (their_profile, their_status) = match read_msg(&mut recv).await? {
            Peer::Hello { profile, status, .. } => (profile, status),
            _ => bail!("esperava Hello"),
        };
        if !self.inner.contacts.lock().unwrap().contains(&id) {
            let _ = self.inner.events.send(PresenceEvent::Unknown { id, profile: their_profile });
            conn.close(0u32.into(), NOT_CONTACT);
            return Ok(());
        }
        if outgoing {
            // Se o outro lado não nos tem como contato, ele fecha logo após o Hello. Espera um instante
            // para não piscar "online" e marca o pedido como entregue/aguardando.
            if let Ok(e) = tokio::time::timeout(Duration::from_millis(400), conn.closed()).await {
                if closed_as_not_contact(&e) {
                    self.update(id, |s| {
                        s.online = false;
                        s.awaiting = true;
                        s.profile = Some(their_profile);
                    });
                }
                return Ok(());
            }
        }
        *self.inner.live.lock().unwrap().entry(id).or_default() += 1;
        let mut last_direct = crate::is_direct(&conn);
        self.update(id, |s| {
            s.online = true;
            s.awaiting = false;
            s.direct = last_direct;
            s.profile = Some(their_profile);
            s.status = Some(their_status);
        });

        let mut out = self.inner.outbound.subscribe();
        let mut path_tick = tokio::time::interval(Duration::from_secs(3));
        let result: Result<()> = async {
            loop {
                tokio::select! {
                    m = out.recv() => {
                        if let Ok(m) = m { write_msg(&mut send, &m).await?; }
                    }
                    m = read_msg(&mut recv) => {
                        match m? {
                            Peer::Profile(p) => self.update(id, |s| s.profile = Some(p)),
                            Peer::Status(st) => self.update(id, |s| s.status = Some(st)),
                            Peer::Hello { .. } => {}
                        }
                    }
                    _ = path_tick.tick() => {
                        // Atualiza quando o hole punching promover a conexão do relay para UDP direto.
                        let dir = crate::is_direct(&conn);
                        if dir != last_direct {
                            last_direct = dir;
                            self.update(id, |s| s.direct = dir);
                        }
                    }
                    _ = conn.closed() => return Ok(()),
                }
            }
        }
        .await;

        let remaining = {
            let mut live = self.inner.live.lock().unwrap();
            let n = live.entry(id).or_default();
            *n = n.saturating_sub(1);
            *n
        };
        if remaining == 0 {
            self.update(id, |s| {
                s.online = false;
                s.status = None;
            });
        }
        result
    }

    fn update(&self, id: EndpointId, f: impl FnOnce(&mut PeerState)) {
        let state = {
            let mut peers = self.inner.peers.lock().unwrap();
            let s = peers.entry(id).or_default();
            f(s);
            s.clone()
        };
        let _ = self.inner.events.send(PresenceEvent::Changed { id, state });
    }
}
