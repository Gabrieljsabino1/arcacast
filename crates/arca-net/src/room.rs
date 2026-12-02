//! Sala compartilhada P2P estilo Discord (`ALPN_ROOM`):
//! - Um anfitrião coordena a lista de participantes, política de entrada (aprovação/remoção)
//!   e o quadro de transmissões ativas (até `MAX_ROOM_STREAMS = 2` simultâneas).
//! - Qualquer membro aprovado na sala pode iniciar ou parar sua própria transmissão de tela;
//!   o vídeo flui direto do PC de quem transmite para quem assiste (sem sobrecarregar o anfitrião).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use arca_proto::{
    Codec, RoomMemberInfo, RoomMsg, RoomSnapshot, RoomStreamInfo, ALPN_ROOM, MAX_CONTROL, MAX_ROOM_STREAMS,
    PROTOCOL_VERSION, ERR_PASSWORD_REQUIRED, ERR_PASSWORD_WRONG};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointId};
use tokio::sync::{mpsc, oneshot, watch};

use crate::media::{JoinPolicy, JoinRequest};

const APPROVAL_TIMEOUT: Duration = Duration::from_secs(120);

async fn read_room(recv: &mut RecvStream) -> Result<RoomMsg> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len).await?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_CONTROL {
        bail!("mensagem de sala grande demais ({len})");
    }
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body).await?;
    RoomMsg::decode(&body)
}

async fn write_room(send: &mut SendStream, msg: &RoomMsg) -> Result<()> {
    send.write_all(&msg.encode()?).await?;
    Ok(())
}

fn close_reason(e: iroh::endpoint::ConnectionError) -> String {
    match e {
        iroh::endpoint::ConnectionError::ApplicationClosed(c) => String::from_utf8_lossy(&c.reason).to_string(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone)]
pub enum RoomHostEvent {
    MemberJoined { id: EndpointId, name: String },
    MemberLeft { id: EndpointId, name: String },
    JoinRequest(JoinRequest),
    JoinResolved { id: EndpointId },
    Updated(RoomSnapshot),
}

struct Participant {
    id: EndpointId,
    conn: Connection,
    name: String,
    color: String,
    decoders: Vec<Codec>,
    stream: Mutex<Option<RoomStreamInfo>>,
    tx: mpsc::UnboundedSender<RoomMsg>,
}

struct RoomHostInner {
    self_id: EndpointId,
    active: AtomicBool,
    owner_profile: Mutex<(String, String, Vec<Codec>)>,
    owner_stream: Mutex<Option<RoomStreamInfo>>,
    policy: AtomicU8,
    contacts: Mutex<HashSet<EndpointId>>,
    approved: Mutex<HashSet<EndpointId>>,
    banned: Mutex<HashSet<EndpointId>>,
    pending: Mutex<HashMap<EndpointId, (JoinRequest, oneshot::Sender<bool>)>>,
    participants: Mutex<HashMap<EndpointId, Arc<Participant>>>,
    events: mpsc::UnboundedSender<RoomHostEvent>,
    /// Senha da sala (só fica na memória de quem hospeda).
    password: Mutex<Option<String>>,
    /// Erros de senha por pessoa: (quantidade, primeiro erro da janela).
    pw_failures: Mutex<HashMap<EndpointId, (u32, std::time::Instant)>>,
}

/// Erros de senha permitidos por pessoa antes de bloquear, e por quanto tempo.
const PW_MAX_FAILURES: u32 = 5;
const PW_BLOCK: Duration = Duration::from_secs(600);

fn same_secret(a: &str, b: &str) -> bool {
    // Comparação em tempo constante (não revela quantos caracteres batem).
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Coordenador local quando este nó cria/hospeda uma sala.
#[derive(Clone)]
pub struct RoomHost {
    inner: Arc<RoomHostInner>,
}

impl RoomHost {
    pub fn new(self_id: EndpointId, nick: String, color: String) -> (Self, mpsc::UnboundedReceiver<RoomHostEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let inner = Arc::new(RoomHostInner {
            self_id,
            active: AtomicBool::new(false),
            owner_profile: Mutex::new((nick, color, vec![Codec::H264, Codec::Hevc, Codec::Av1])),
            owner_stream: Mutex::new(None),
            policy: AtomicU8::new(1), // ContactsOrAsk
            contacts: Mutex::new(HashSet::new()),
            approved: Mutex::new(HashSet::new()),
            banned: Mutex::new(HashSet::new()),
            pending: Mutex::new(HashMap::new()),
            participants: Mutex::new(HashMap::new()),
            events: tx,
            password: Mutex::new(None),
            pw_failures: Mutex::new(HashMap::new()),
        });
        (Self { inner }, rx)
    }

    pub fn open(&self, policy: JoinPolicy) {
        self.inner.approved.lock().unwrap().clear();
        self.inner.banned.lock().unwrap().clear();
        self.inner.pending.lock().unwrap().clear();
        self.set_policy(policy);
        self.inner.active.store(true, Ordering::Release);
        self.broadcast_state();
    }

    /// Define ou remove a senha da sala (vazia = sem senha). Quem já entrou continua na sala.
    pub fn set_password(&self, password: Option<String>) {
        let pw = password.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        *self.inner.password.lock().unwrap() = pw;
        self.inner.pw_failures.lock().unwrap().clear();
    }

    pub fn has_password(&self) -> bool {
        self.inner.password.lock().unwrap().is_some()
    }

    fn pw_blocked(&self, id: &EndpointId) -> bool {
        let mut f = self.inner.pw_failures.lock().unwrap();
        match f.get(id) {
            Some((_, since)) if since.elapsed() > PW_BLOCK => {
                f.remove(id);
                false
            }
            Some((n, _)) => *n >= PW_MAX_FAILURES,
            None => false,
        }
    }

    fn pw_failed(&self, id: EndpointId) {
        let mut f = self.inner.pw_failures.lock().unwrap();
        let e = f.entry(id).or_insert((0, std::time::Instant::now()));
        e.0 += 1;
    }

    pub fn is_open(&self) -> bool {
        self.inner.active.load(Ordering::Acquire)
    }

    pub fn close(&self, reason: &str) {
        self.inner.active.store(false, Ordering::Release);
        *self.inner.owner_stream.lock().unwrap() = None;
        for (_, p) in self.inner.participants.lock().unwrap().drain() {
            let _ = p.tx.send(RoomMsg::Closed { reason: reason.to_string() });
            p.conn.close(1u32.into(), reason.as_bytes());
        }
        for (_, (_, tx)) in self.inner.pending.lock().unwrap().drain() {
            let _ = tx.send(false);
        }
    }

    pub fn set_owner_profile(&self, nick: String, color: String, decoders: Vec<Codec>) {
        *self.inner.owner_profile.lock().unwrap() = (nick, color, decoders);
        if self.is_open() {
            self.broadcast_state();
        }
    }

    pub fn set_owner_stream(&self, stream: Option<RoomStreamInfo>) -> Result<()> {
        if stream.is_some() {
            let others_streaming = self
                .inner
                .participants
                .lock()
                .unwrap()
                .values()
                .filter(|p| p.stream.lock().unwrap().is_some())
                .count();
            if others_streaming >= MAX_ROOM_STREAMS {
                bail!("já existem {MAX_ROOM_STREAMS} transmissões simultâneas na sala");
            }
        }
        *self.inner.owner_stream.lock().unwrap() = stream;
        if self.is_open() {
            self.broadcast_state();
        }
        Ok(())
    }

    pub fn set_policy(&self, p: JoinPolicy) {
        let v = match p {
            JoinPolicy::Open => 0,
            JoinPolicy::ContactsOrAsk => 1,
            JoinPolicy::AskAll => 2,
        };
        self.inner.policy.store(v, Ordering::Relaxed);
    }

    pub fn policy(&self) -> JoinPolicy {
        match self.inner.policy.load(Ordering::Relaxed) {
            0 => JoinPolicy::Open,
            2 => JoinPolicy::AskAll,
            _ => JoinPolicy::ContactsOrAsk,
        }
    }

    pub fn set_contacts(&self, ids: impl IntoIterator<Item = EndpointId>) {
        *self.inner.contacts.lock().unwrap() = ids.into_iter().collect();
    }

    pub fn pending_requests(&self) -> Vec<JoinRequest> {
        self.inner.pending.lock().unwrap().values().map(|(r, _)| r.clone()).collect()
    }

    pub fn respond(&self, id: EndpointId, accept: bool) {
        if let Some((_, tx)) = self.inner.pending.lock().unwrap().remove(&id) {
            let _ = tx.send(accept);
        }
        let _ = self.inner.events.send(RoomHostEvent::JoinResolved { id });
    }

    pub fn kick(&self, id: EndpointId) {
        self.inner.banned.lock().unwrap().insert(id);
        self.inner.approved.lock().unwrap().remove(&id);
        if let Some(p) = self.inner.participants.lock().unwrap().remove(&id) {
            let _ = p.tx.send(RoomMsg::Closed { reason: "removido da sala".into() });
            p.conn.close(8u32.into(), b"removido da sala");
        }
        self.broadcast_state();
    }

    /// Todos os IDs atualmente na sala (para autorizar automaticamente nas transmissões P2P dos membros).
    pub fn member_ids(&self) -> Vec<EndpointId> {
        let mut out = vec![self.inner.self_id];
        out.extend(self.inner.participants.lock().unwrap().keys().copied());
        out
    }

    pub fn snapshot(&self) -> RoomSnapshot {
        let (owner_name, owner_color, owner_dec) = self.inner.owner_profile.lock().unwrap().clone();
        let mut members = Vec::new();
        let mut streams = Vec::new();
        let mut common: HashSet<Codec> = owner_dec.into_iter().collect();
        common.insert(Codec::H264);

        members.push(RoomMemberInfo {
            id: *self.inner.self_id.as_bytes(),
            name: owner_name.clone(),
            color: owner_color,
            is_owner: true,
            direct: true,
            rtt_ms: 0,
        });
        if let Some(s) = self.inner.owner_stream.lock().unwrap().clone() {
            streams.push(s);
        }

        let parts: Vec<_> = self.inner.participants.lock().unwrap().values().cloned().collect();
        for p in parts {
            let p_set: HashSet<Codec> = p.decoders.iter().copied().collect();
            common.retain(|c| *c == Codec::H264 || p_set.contains(c));
            members.push(RoomMemberInfo {
                id: *p.id.as_bytes(),
                name: p.name.clone(),
                color: p.color.clone(),
                is_owner: false,
                direct: crate::is_direct(&p.conn),
                rtt_ms: crate::path_rtt_ms(&p.conn) as u16,
            });
            if let Some(s) = p.stream.lock().unwrap().clone() {
                streams.push(s);
            }
        }

        let mut common_codecs = vec![Codec::H264];
        if common.contains(&Codec::Hevc) {
            common_codecs.push(Codec::Hevc);
        }
        if common.contains(&Codec::Av1) {
            common_codecs.push(Codec::Av1);
        }

        RoomSnapshot { room_id: *self.inner.self_id.as_bytes(), owner_name, members, streams, common_codecs }
    }

    pub fn broadcast_state(&self) {
        if !self.is_open() {
            return;
        }
        let snap = self.snapshot();
        let msg = RoomMsg::State(snap.clone());
        for p in self.inner.participants.lock().unwrap().values() {
            let _ = p.tx.send(msg.clone());
        }
        let _ = self.inner.events.send(RoomHostEvent::Updated(snap));
    }

    pub async fn handle_connection(&self, conn: Connection) -> Result<()> {
        if !self.is_open() {
            conn.close(6u32.into(), b"esta sala nao esta aberta agora");
            return Ok(());
        }
        let id = conn.remote_id();
        if self.inner.banned.lock().unwrap().contains(&id) {
            conn.close(8u32.into(), b"removido da sala");
            return Ok(());
        }
        let (mut send, mut recv) = conn.accept_bi().await.context("controle da sala")?;
        let (name, color, decoders) = match read_room(&mut recv).await? {
            RoomMsg::Join { version, name, color, decoders } => {
                if version != PROTOCOL_VERSION {
                    conn.close(3u32.into(), b"versao incompativel - atualize o ArcaCast");
                    bail!("versão incompatível: {version}");
                }
                let name: String = name.chars().take(24).collect();
                (name, color, decoders)
            }
            other => bail!("esperava Join, veio {other:?}"),
        };

        // Sala com senha: quem acertar entra direto (sem pedir aceitação). Quem já entrou nesta sala
        // (reconexão) não precisa digitar de novo.
        let password = self.inner.password.lock().unwrap().clone();
        if let Some(pw) = password.filter(|_| !self.inner.approved.lock().unwrap().contains(&id)) {
            if self.pw_blocked(&id) {
                conn.close(9u32.into(), b"muitas tentativas de senha - espere 10 minutos");
                return Ok(());
            }
            write_room(&mut send, &RoomMsg::PasswordRequired { wrong: false }).await?;
            match tokio::time::timeout(Duration::from_secs(30), read_room(&mut recv)).await {
                Ok(Ok(RoomMsg::Password(p))) if same_secret(p.trim(), &pw) => {
                    self.inner.pw_failures.lock().unwrap().remove(&id);
                    self.inner.approved.lock().unwrap().insert(id);
                }
                Ok(Ok(RoomMsg::Password(_))) => {
                    self.pw_failed(id);
                    tracing::info!("sala: senha incorreta de {}", id.fmt_short());
                    let _ = write_room(&mut send, &RoomMsg::PasswordRequired { wrong: true }).await;
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    conn.close(10u32.into(), b"senha incorreta");
                    return Ok(());
                }
                _ => {
                    conn.close(10u32.into(), b"senha necessaria");
                    return Ok(());
                }
            }
        }

        let needs_ok = !self.inner.approved.lock().unwrap().contains(&id)
            && match self.policy() {
                JoinPolicy::Open => false,
                JoinPolicy::ContactsOrAsk => !self.inner.contacts.lock().unwrap().contains(&id),
                JoinPolicy::AskAll => true,
            };
        if needs_ok {
            write_room(&mut send, &RoomMsg::Pending).await?;
            let (tx, rx) = oneshot::channel();
            let req = JoinRequest { id, name: name.clone(), color: color.clone() };
            self.inner.pending.lock().unwrap().insert(id, (req.clone(), tx));
            let _ = self.inner.events.send(RoomHostEvent::JoinRequest(req));
            let accepted = tokio::select! {
                r = rx => r.unwrap_or(false),
                _ = conn.closed() => false,
                _ = tokio::time::sleep(APPROVAL_TIMEOUT) => false,
            };
            if self.inner.pending.lock().unwrap().remove(&id).is_some() {
                let _ = self.inner.events.send(RoomHostEvent::JoinResolved { id });
            }
            if !accepted {
                conn.close(7u32.into(), b"o anfitriao recusou a entrada");
                return Ok(());
            }
        }
        self.inner.approved.lock().unwrap().insert(id);

        let (tx, mut rx) = mpsc::unbounded_channel();
        let part = Arc::new(Participant {
            id,
            conn: conn.clone(),
            name: name.clone(),
            color: color.clone(),
            decoders,
            stream: Mutex::new(None),
            tx,
        });
        if let Some(old) = self.inner.participants.lock().unwrap().insert(id, part.clone()) {
            old.conn.close(4u32.into(), b"replaced");
        }
        let _ = self.inner.events.send(RoomHostEvent::MemberJoined { id, name: name.clone() });
        self.broadcast_state();

        let mut rtt_tick = tokio::time::interval(Duration::from_secs(4));
        let res: Result<()> = async {
            loop {
                tokio::select! {
                    out = rx.recv() => {
                        let Some(m) = out else { break };
                        write_room(&mut send, &m).await?;
                    }
                    msg = read_room(&mut recv) => {
                        match msg? {
                            RoomMsg::SetStream(mut s) => {
                                if let Some(info) = &mut s {
                                    // Garante que um peer não falsifique o streamer_id de outro.
                                    info.streamer_id = *id.as_bytes();
                                    info.streamer_name = name.clone();
                                    info.streamer_color = color.clone();
                                    let active_others = self.active_streams_excluding(id);
                                    if active_others >= MAX_ROOM_STREAMS {
                                        write_room(&mut send, &RoomMsg::StreamRejected {
                                            reason: format!("Limite de {MAX_ROOM_STREAMS} transmissões simultâneas na sala atingido."),
                                        }).await?;
                                        continue;
                                    }
                                }
                                *part.stream.lock().unwrap() = s;
                                self.broadcast_state();
                            }
                            RoomMsg::Ping { t_us } => write_room(&mut send, &RoomMsg::Pong { t_us }).await?,
                            _ => {}
                        }
                    }
                    _ = rtt_tick.tick() => {
                        self.broadcast_state();
                    }
                    _ = conn.closed() => return Ok(()),
                }
            }
            Ok(())
        }
        .await;

        {
            let mut parts = self.inner.participants.lock().unwrap();
            if parts.get(&id).is_some_and(|p| Arc::ptr_eq(p, &part)) {
                parts.remove(&id);
            }
        }
        let _ = self.inner.events.send(RoomHostEvent::MemberLeft { id, name });
        self.broadcast_state();
        res
    }

    fn active_streams_excluding(&self, exclude: EndpointId) -> usize {
        let mut n = usize::from(self.inner.owner_stream.lock().unwrap().is_some());
        for (id, p) in self.inner.participants.lock().unwrap().iter() {
            if *id != exclude && p.stream.lock().unwrap().is_some() {
                n += 1;
            }
        }
        n
    }
}

// -----------------------------------------------------------------------------
// Cliente da Sala (quando entramos na sala de um contato)

#[derive(Debug, Clone)]
pub enum RoomClientEvent {
    Pending,
    State(RoomSnapshot),
    StreamRejected(String),
    Closed(String),
}

pub struct RoomClient {
    pub room_id: EndpointId,
    conn: Connection,
    tx: mpsc::UnboundedSender<RoomMsg>,
    latest: watch::Receiver<Option<RoomSnapshot>>,
}

impl RoomClient {
    pub async fn connect(
        ep: &Endpoint,
        room_id: EndpointId,
        name: String,
        color: String,
        decoders: Vec<Codec>,
        password: Option<String>,
        mut on_pending: impl FnMut() + Send,
    ) -> Result<(Self, mpsc::UnboundedReceiver<RoomClientEvent>)> {
        let conn = tokio::time::timeout(Duration::from_secs(20), ep.connect(room_id, ALPN_ROOM))
            .await
            .map_err(|_| anyhow!("não foi possível alcançar a sala (anfitrião offline ou sem caminho de rede)"))?
            .context("conectando à sala")?;
        let (mut send, mut recv) = conn.open_bi().await?;
        write_room(&mut send, &RoomMsg::Join { version: PROTOCOL_VERSION, name, color, decoders }).await?;

        let mut first = read_room(&mut recv).await;
        if matches!(first, Ok(RoomMsg::PasswordRequired { .. })) {
            let Some(p) = password.filter(|p| !p.trim().is_empty()) else {
                conn.close(0u32.into(), b"bye");
                bail!("{ERR_PASSWORD_REQUIRED}");
            };
            write_room(&mut send, &RoomMsg::Password(p)).await?;
            first = read_room(&mut recv).await;
            if matches!(first, Ok(RoomMsg::PasswordRequired { .. })) {
                conn.close(0u32.into(), b"bye");
                bail!("{ERR_PASSWORD_WRONG}");
            }
        }
        if matches!(first, Ok(RoomMsg::Pending)) {
            on_pending();
            first = read_room(&mut recv).await;
        }
        let initial_snap = match first {
            Ok(RoomMsg::State(s)) => s,
            Ok(RoomMsg::Closed { reason }) => bail!("{reason}"),
            Ok(other) => bail!("resposta inesperada da sala: {other:?}"),
            Err(_) => {
                let reason = tokio::time::timeout(Duration::from_secs(2), conn.closed()).await.map(close_reason);
                bail!("{}", reason.unwrap_or_else(|_| "conexão encerrada".into()));
            }
        };

        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        let _ = ev_tx.send(RoomClientEvent::State(initial_snap.clone()));
        let (state_tx, state_rx) = watch::channel(Some(initial_snap));
        let (out_tx, mut out_rx) = mpsc::unbounded_channel();
        let conn2 = conn.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    out = out_rx.recv() => {
                        let Some(m) = out else { break };
                        if write_room(&mut send, &m).await.is_err() { break; }
                    }
                    msg = read_room(&mut recv) => {
                        match msg {
                            Ok(RoomMsg::State(s)) => {
                                let _ = state_tx.send(Some(s.clone()));
                                let _ = ev_tx.send(RoomClientEvent::State(s));
                            }
                            Ok(RoomMsg::StreamRejected { reason }) => {
                                let _ = ev_tx.send(RoomClientEvent::StreamRejected(reason));
                            }
                            Ok(RoomMsg::Closed { reason }) => {
                                let _ = ev_tx.send(RoomClientEvent::Closed(reason));
                                return;
                            }
                            Ok(RoomMsg::Pong { .. }) | Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                }
            }
            let reason = close_reason(conn2.closed().await);
            let _ = ev_tx.send(RoomClientEvent::Closed(reason));
        });

        Ok((Self { room_id, conn, tx: out_tx, latest: state_rx }, ev_rx))
    }

    pub fn set_stream(&self, stream: Option<RoomStreamInfo>) -> Result<()> {
        self.tx.send(RoomMsg::SetStream(stream)).map_err(|_| anyhow!("desconectado da sala"))
    }

    pub fn snapshot(&self) -> Option<RoomSnapshot> {
        self.latest.borrow().clone()
    }

    pub fn close(&self) {
        self.conn.close(0u32.into(), b"bye");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_stream(id: EndpointId, title: &str) -> RoomStreamInfo {
        RoomStreamInfo {
            streamer_id: *id.as_bytes(),
            streamer_name: "Tester".into(),
            streamer_color: "#FF5500".into(),
            title: title.into(),
            codec: Codec::H264,
            width: 1920,
            height: 1080,
            fps: 60,
            has_audio: true,
            viewers: 0,
        }
    }

    #[tokio::test]
    async fn password_room_asks_checks_and_blocks_after_failures() {
        let ep_owner = crate::bind_online(iroh::SecretKey::generate(), vec![ALPN_ROOM.to_vec()]).await;
        let ep_a = crate::bind_online(iroh::SecretKey::generate(), vec![ALPN_ROOM.to_vec()]).await;
        let ep_b = crate::bind_online(iroh::SecretKey::generate(), vec![ALPN_ROOM.to_vec()]).await;
        let (room, _ev) = RoomHost::new(ep_owner.id(), "Owner".into(), "#FF5500".into());
        room.open(JoinPolicy::AskAll);
        room.set_password(Some(" segredo ".into()));
        let (room_srv, ep_srv) = (room.clone(), ep_owner.clone());
        let srv = tokio::spawn(async move {
            while let Some(inc) = ep_srv.accept().await {
                let r = room_srv.clone();
                tokio::spawn(async move {
                    if let Ok(conn) = inc.await {
                        let _ = r.handle_connection(conn).await;
                    }
                });
            }
        });
        let join = |ep: Endpoint, pw: Option<&str>| {
            let (owner, pw) = (ep_owner.id(), pw.map(String::from));
            async move { RoomClient::connect(&ep, owner, "A".into(), "#fff".into(), vec![Codec::H264], pw, || {}).await }
        };

        let e = join(ep_a.clone(), None).await.err().expect("sem senha não entra").to_string();
        assert_eq!(e, ERR_PASSWORD_REQUIRED);
        let e = join(ep_a.clone(), Some("errada")).await.err().expect("senha errada não entra").to_string();
        assert_eq!(e, ERR_PASSWORD_WRONG);
        // Senha certa entra direto, mesmo com "todos pedem para entrar" (espaços nas pontas não contam).
        let (client, _rx) = join(ep_a.clone(), Some("segredo ")).await.expect("senha certa entra");
        assert!(client.snapshot().unwrap().members.iter().any(|m| m.id == *ep_a.id().as_bytes()));

        // Depois de 5 erros, nem a senha certa entra (bloqueio de 10 min).
        for _ in 0..5 {
            assert!(join(ep_b.clone(), Some("x")).await.is_err());
        }
        assert!(join(ep_b.clone(), Some("segredo")).await.is_err());
        srv.abort();
    }

    #[tokio::test]
    async fn shared_room_supports_two_concurrent_streams_and_rejects_third() {
        let k_owner = iroh::SecretKey::generate();
        let k_a = iroh::SecretKey::generate();
        let k_b = iroh::SecretKey::generate();

        let ep_owner = crate::bind_online(k_owner, vec![ALPN_ROOM.to_vec()]).await;
        let ep_a = crate::bind_online(k_a, vec![ALPN_ROOM.to_vec()]).await;
        let ep_b = crate::bind_online(k_b, vec![ALPN_ROOM.to_vec()]).await;

        let (room, _ev) = RoomHost::new(ep_owner.id(), "Owner".into(), "#FF5500".into());
        room.open(JoinPolicy::Open);

        let room_srv = room.clone();
        let ep_srv = ep_owner.clone();
        let srv = tokio::spawn(async move {
            while let Some(inc) = ep_srv.accept().await {
                let r = room_srv.clone();
                tokio::spawn(async move {
                    if let Ok(conn) = inc.await {
                        let _ = r.handle_connection(conn).await;
                    }
                });
            }
        });

        let (client_a, _rx_a) = RoomClient::connect(
            &ep_a,
            ep_owner.id(),
            "Alice".into(),
            "#6EA8FE".into(),
            vec![Codec::H264, Codec::Av1],
            None,
            || {},
        )
        .await
        .unwrap();
        let (client_b, mut rx_b) = RoomClient::connect(
            &ep_b,
            ep_owner.id(),
            "Bob".into(),
            "#7EE0B5".into(),
            vec![Codec::H264], // Sem AV1/HEVC -> interseção deve ser só H.264!
            None,
            || {},
        )
        .await
        .unwrap();

        // 1ª transmissão: Owner
        room.set_owner_stream(Some(dummy_stream(ep_owner.id(), "Tela 1"))).unwrap();
        // 2ª transmissão simultânea: Alice
        client_a.set_stream(Some(dummy_stream(ep_a.id(), "Tela 2"))).unwrap();
        tokio::time::sleep(Duration::from_millis(120)).await;

        let snap = room.snapshot();
        assert_eq!(snap.members.len(), 3);
        assert_eq!(snap.streams.len(), 2);
        assert_eq!(snap.common_codecs, vec![Codec::H264]);

        // 3ª transmissão simultânea (Bob) deve ser rejeitada pelo limite MAX_ROOM_STREAMS = 2!
        client_b.set_stream(Some(dummy_stream(ep_b.id(), "Tela 3"))).unwrap();
        let mut rejected = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while tokio::time::Instant::now() < deadline {
            if let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(200), rx_b.recv()).await {
                if matches!(ev, RoomClientEvent::StreamRejected(_)) {
                    rejected = true;
                    break;
                }
            }
        }
        assert!(rejected, "esperava StreamRejected na 3ª transmissão simultânea");
        assert_eq!(room.snapshot().streams.len(), 2);

        client_a.close();
        client_b.close();
        room.close("fim");
        srv.abort();
        ep_owner.close().await;
        ep_a.close().await;
        ep_b.close().await;
    }
}
