//! Atualizações pelo GitHub Releases (mesmo esquema da Babi), com duas verificações independentes:
//!
//! 1. Assinatura Ed25519 (tauri-plugin-updater / minisign): prova que o pacote foi gerado por quem tem
//!    a chave privada do ArcaCast. Sem a chave ninguém publica uma atualização válida, mesmo com acesso
//!    ao repositório.
//! 2. SHA-256 publicado no `latest.json`: os bytes baixados precisam bater com o hash calculado pelo
//!    pipeline de release (`scripts/add-sha256.mjs`).
//!
//! A atualização só é instalada se as duas conferirem.

use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::ipc::Channel;
use tauri::AppHandle;
use tauri_plugin_updater::UpdaterExt;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    pub notes: Option<String>,
    pub date: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UpdateEvent {
    #[serde(rename_all = "camelCase")]
    Progress { downloaded: u64, total: u64 },
    Verifying,
    Installing,
    #[serde(rename_all = "camelCase")]
    Error { message: String },
}

pub async fn check(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let update = updater.check().await.map_err(|e| format!("Não consegui verificar atualizações: {e}"))?;
    Ok(update.map(|u| UpdateInfo {
        version: u.version.clone(),
        current_version: u.current_version.clone(),
        notes: u.body.clone(),
        date: u.date.map(|d| d.to_string()),
    }))
}

/// SHA-256 esperado para o pacote escolhido pelo updater: o campo `platforms.<chave>.sha256`
/// (adicionado pelo workflow de release) da entrada cuja `url` é a que está sendo baixada.
fn expected_sha256(raw: &serde_json::Value, download_url: &str) -> Option<String> {
    raw.get("platforms")?
        .as_object()?
        .values()
        .find(|p| p.get("url").and_then(|u| u.as_str()) == Some(download_url))?
        .get("sha256")?
        .as_str()
        .map(|s| s.trim().to_lowercase())
}

pub async fn install(app: &AppHandle, on_event: &Channel<UpdateEvent>) -> Result<(), String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let update = updater
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Nenhuma atualização disponível.".to_string())?;

    let expected = expected_sha256(&update.raw_json, update.download_url.as_str()).ok_or_else(|| {
        format!(
            "A atualização {} não traz o hash SHA-256 para este sistema. Por segurança ela não será instalada.",
            update.version
        )
    })?;

    let mut downloaded: u64 = 0;
    // `download` já recusa pacotes cuja assinatura não confere.
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                let _ = on_event.send(UpdateEvent::Progress { downloaded, total: total.unwrap_or(0) });
            },
            || {},
        )
        .await
        .map_err(|e| format!("Falha ao baixar ou validar a assinatura da atualização: {e}"))?;

    let _ = on_event.send(UpdateEvent::Verifying);
    let actual = hex::encode(Sha256::digest(&bytes));
    if actual != expected {
        return Err(format!(
            "O SHA-256 da atualização não confere. Ela não foi instalada.\nEsperado: {expected}\nRecebido: {actual}"
        ));
    }

    let _ = on_event.send(UpdateEvent::Installing);
    update.install(&bytes).map_err(|e| format!("Falha ao instalar: {e}"))?;
    // No Windows o instalador fecha o app sozinho e abre a versão nova no fim.
    app.restart();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_platform_hash() {
        let raw = serde_json::json!({
            "platforms": {
                "windows-x86_64": {"url": "https://a/x.exe", "signature": "y", "sha256": "ABC"},
                "linux-x86_64": {"url": "https://a/x.AppImage", "signature": "y"}
            }
        });
        assert_eq!(expected_sha256(&raw, "https://a/x.exe").as_deref(), Some("abc"));
        assert_eq!(expected_sha256(&raw, "https://a/x.AppImage"), None);
        assert_eq!(expected_sha256(&raw, "https://evil/x.exe"), None);
    }
}
