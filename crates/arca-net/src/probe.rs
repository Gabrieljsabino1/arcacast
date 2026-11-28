//! Sonda de conectividade: mede caminho, RTT (datagramas) e throughput (stream).

use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use iroh::endpoint::Connection;
use iroh::{Endpoint, EndpointId};

use crate::{describe_paths, is_direct, ALPN_PROBE};

#[derive(Debug)]
pub struct ProbeReport {
    pub connect_time: Duration,
    pub direct: bool,
    pub paths: String,
    pub datagram_rtt_ms: Vec<f64>,
    pub datagrams_lost: usize,
    pub max_datagram: Option<usize>,
    pub upload_mbps: f64,
}

/// Lado servidor: atende sondas para sempre.
pub async fn serve(ep: Endpoint) -> Result<()> {
    while let Some(incoming) = ep.accept().await {
        tokio::spawn(async move {
            let conn = match incoming.await {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!("conexão recusada: {e:#}");
                    return;
                }
            };
            let remote = conn.remote_id();
            println!("conexão de {} — {}", remote.fmt_short(), describe_paths(&conn));
            if let Err(e) = handle(conn).await {
                tracing::debug!("sonda encerrada: {e:#}");
            }
        });
    }
    Ok(())
}

async fn handle(conn: Connection) -> Result<()> {
    let echo = conn.clone();
    let datagrams = tokio::spawn(async move {
        while let Ok(d) = echo.read_datagram().await {
            let _ = echo.send_datagram(d);
        }
    });
    // Throughput: lê tudo e responde quantos bytes recebeu.
    let (mut send, mut recv) = conn.accept_bi().await?;
    let mut total = 0u64;
    let mut buf = vec![0u8; 64 * 1024];
    while let Some(n) = recv.read(&mut buf).await? {
        total += n as u64;
    }
    send.write_all(&total.to_le_bytes()).await?;
    send.finish()?;
    println!("  recebidos {:.1} MB — {}", total as f64 / 1e6, describe_paths(&conn));
    conn.closed().await;
    datagrams.abort();
    Ok(())
}

/// Lado cliente: conecta só pelo ID (descoberta) e mede.
pub async fn run(ep: &Endpoint, target: EndpointId, upload_secs: u64) -> Result<ProbeReport> {
    let t0 = Instant::now();
    let conn = ep.connect(target, ALPN_PROBE).await.context("conectando")?;
    let connect_time = t0.elapsed();

    // Dá um tempo para o hole punching promover o caminho direto.
    let deadline = Instant::now() + Duration::from_secs(3);
    while !is_direct(&conn) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    // RTT por datagramas (caminho que a mídia de áudio vai usar).
    let mut rtts = Vec::new();
    let mut lost = 0;
    for i in 0u32..20 {
        let sent = Instant::now();
        conn.send_datagram(bytes::Bytes::copy_from_slice(&i.to_le_bytes()))
            .map_err(|e| anyhow!("send_datagram: {e}"))?;
        match tokio::time::timeout(Duration::from_millis(1000), conn.read_datagram()).await {
            Ok(Ok(d)) if d.as_ref() == i.to_le_bytes() => rtts.push(sent.elapsed().as_secs_f64() * 1000.0),
            _ => lost += 1,
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Throughput de upload por stream confiável.
    let (mut send, mut recv) = conn.open_bi().await?;
    let chunk = vec![0xA5u8; 64 * 1024];
    let start = Instant::now();
    let end = start + Duration::from_secs(upload_secs);
    while Instant::now() < end {
        send.write_all(&chunk).await?;
    }
    send.finish()?;
    let mut ack = [0u8; 8];
    recv.read_exact(&mut ack).await?;
    let received = u64::from_le_bytes(ack);
    let upload_mbps = received as f64 * 8.0 / start.elapsed().as_secs_f64() / 1e6;

    let report = ProbeReport {
        connect_time,
        direct: is_direct(&conn),
        paths: describe_paths(&conn),
        datagram_rtt_ms: rtts,
        datagrams_lost: lost,
        max_datagram: conn.max_datagram_size(),
        upload_mbps,
    };
    conn.close(0u32.into(), b"ok");
    Ok(report)
}
