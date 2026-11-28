//! Perfil e contatos salvos localmente em %APPDATA%\ArcaCast (JSON).

use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub nick: String,
    pub color: String,
}

impl Default for Profile {
    fn default() -> Self {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "Arca".into());
        Self { nick: user, color: "#FF5500".into() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Contact {
    /// EndpointId em hexadecimal.
    pub id: String,
    pub nick: String,
    pub color: String,
    /// Já houve uma conexão de presença completa (o outro lado também nos tem). `false` = pedido de
    /// amizade enviado e ainda sem resposta. Contatos de versões antigas contam como confirmados.
    #[serde(default = "yes")]
    pub confirmed: bool,
}

fn yes() -> bool {
    true
}

fn default_relay_slots() -> u8 {
    2
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CloseAction {
    /// Pergunta ao usuário se quer minimizar na bandeja ou fechar tudo.
    #[default]
    Ask,
    /// Minimiza direto para os ícones ocultos da bandeja.
    Tray,
    /// Encerra completamente o aplicativo.
    Quit,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Store {
    pub profile: Profile,
    pub contacts: Vec<Contact>,
    /// Legado (até v0.4): quantos espectadores repassar. Desde a v0.5.0 o repasse é automático
    /// (`commands::AUTO_RELAY_SLOTS`); o campo fica só para ler `store.json` antigos.
    #[serde(default = "default_relay_slots")]
    pub relay_slots: u8,
    /// Comportamento ao fechar a janela principal (X / Alt+F4).
    #[serde(default)]
    pub close_action: CloseAction,
    /// Pedidos de amizade recusados (EndpointId em hex): não voltam a aparecer.
    #[serde(default)]
    pub ignored: Vec<String>,
    /// Instala sozinho as versões novas publicadas no GitHub (quando não está numa sala).
    #[serde(default = "yes")]
    pub auto_update: bool,
    /// Modo de encoder que funcionou por "placa / driver" (ex.: GPUs antigas precisam do compatível).
    /// Driver atualizado = chave nova = tenta o modo normal de novo.
    #[serde(default)]
    pub encoder_modes: std::collections::HashMap<String, String>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            profile: Profile::default(),
            contacts: Vec::new(),
            relay_slots: default_relay_slots(),
            close_action: CloseAction::Ask,
            ignored: Vec::new(),
            auto_update: true,
            encoder_modes: Default::default(),
        }
    }
}

/// `ARCA_PROFILE` separa identidade e dados (útil para rodar duas instâncias de teste).
fn path() -> PathBuf {
    let name = match std::env::var("ARCA_PROFILE") {
        Ok(p) if !p.is_empty() => format!("store-{p}.json"),
        _ => "store.json".into(),
    };
    arca_net::identity::data_dir().join(name)
}

impl Store {
    pub fn load() -> Self {
        std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let p = path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, p)?;
        Ok(())
    }
}
