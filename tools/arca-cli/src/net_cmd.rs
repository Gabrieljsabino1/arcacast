use anyhow::Result;
use arca_net::{identity, probe, ALPN_PROBE};
use clap::Subcommand;

#[derive(Subcommand)]
pub enum NetCmd {
    /// Mostra (ou cria) a identidade local
    Id {
        /// Perfil alternativo (para testar dois nós na mesma máquina)
        #[arg(long)]
        profile: Option<String>,
    },
    /// Espera sondas de outros nós
    Listen {
        #[arg(long)]
        profile: Option<String>,
    },
    /// Conecta a um nó pelo ID e mede caminho, RTT e throughput
    Probe {
        target: String,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long, default_value_t = 3)]
        secs: u64,
    },
}

pub fn run(cmd: NetCmd) -> Result<()> {
    let rt = tokio::runtime::Runtime::new()?;
    rt.block_on(async move {
        match cmd {
            NetCmd::Id { profile } => {
                let key = identity::default_identity(profile.as_deref())?;
                println!("{}", key.public());
                Ok(())
            }
            NetCmd::Listen { profile } => {
                let key = identity::default_identity(profile.as_deref())?;
                let ep = arca_net::bind(key, vec![ALPN_PROBE.to_vec()]).await?;
                ep.online().await;
                println!("ouvindo como {}", ep.id());
                println!("relay: {:?}", ep.addr().relay_urls().collect::<Vec<_>>());
                probe::serve(ep).await
            }
            NetCmd::Probe { target, profile, secs } => {
                let key = identity::default_identity(profile.as_deref())?;
                let ep = arca_net::bind(key, vec![]).await?;
                let target: iroh::EndpointId = target.parse()?;
                let r = probe::run(&ep, target, secs).await?;
                let mut rtts = r.datagram_rtt_ms.clone();
                rtts.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let med = rtts.get(rtts.len() / 2).copied().unwrap_or(f64::NAN);
                println!("conectou em {:.0} ms", r.connect_time.as_secs_f64() * 1000.0);
                println!("caminho: {} ({})", if r.direct { "DIRETO" } else { "RELAY" }, r.paths);
                println!("datagramas: rtt mediano={med:.2} ms perdidos={}/20 tamanho máx={:?}", r.datagrams_lost, r.max_datagram);
                println!("upload: {:.1} Mbps", r.upload_mbps);
                ep.close().await;
                Ok(())
            }
        }
    })
}
