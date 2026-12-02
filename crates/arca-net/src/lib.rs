//! Rede P2P do ArcaCast sobre iroh (QUIC com hole punching; relays públicos só para sinalização).

pub mod identity;
pub mod media;
pub mod presence;
pub mod probe;
pub mod room;

use anyhow::Result;
use iroh::endpoint::presets;
use iroh::{Endpoint, SecretKey};

/// ALPN da sonda de conectividade.
pub const ALPN_PROBE: &[u8] = b"arcacast/probe/1";

/// Cria o endpoint com descoberta pela DNS da n0 e relays públicos padrão.
pub async fn bind(secret: SecretKey, alpns: Vec<Vec<u8>>) -> Result<Endpoint> {
    let ep = Endpoint::builder(presets::N0).secret_key(secret).alpns(alpns).bind().await?;
    Ok(ep)
}

/// Testes: `bind` e espera o endpoint ficar online (relay de casa conectado e endereço publicado na
/// DNS da n0). Sem isso, conectar logo depois do `bind` dava "No addressing information available"
/// em redes com mais latência até a n0 (publicar levava ~0,9 s).
#[cfg(test)]
pub(crate) async fn bind_online(secret: SecretKey, alpns: Vec<Vec<u8>>) -> Endpoint {
    let ep = bind(secret, alpns).await.expect("bind");
    let _ = tokio::time::timeout(std::time::Duration::from_secs(15), ep.online()).await;
    ep
}

/// Descrição curta do caminho em uso por uma conexão.
pub fn describe_paths(conn: &iroh::endpoint::Connection) -> String {
    let paths = conn.paths();
    let mut parts = Vec::new();
    for p in paths.iter() {
        let kind = if p.is_relay() { "RELAY" } else { "DIRETO" };
        let sel = if p.is_selected() { "*" } else { " " };
        parts.push(format!("{sel}{kind} {:?} rtt={:.1}ms", p.remote_addr(), p.rtt().as_secs_f64() * 1000.0));
    }
    if parts.is_empty() {
        "sem caminhos".into()
    } else {
        parts.join(" | ")
    }
}

/// O caminho selecionado é direto (UDP/IP, sem relay)?
pub fn is_direct(conn: &iroh::endpoint::Connection) -> bool {
    conn.paths().iter().any(|p| p.is_selected() && p.is_ip())
}

/// RTT atual em milissegundos do caminho selecionado.
pub fn path_rtt_ms(conn: &iroh::endpoint::Connection) -> f64 {
    conn.paths().iter().filter(|p| p.is_selected()).map(|p| p.rtt().as_secs_f64() * 1000.0).next().unwrap_or(0.0)
}
