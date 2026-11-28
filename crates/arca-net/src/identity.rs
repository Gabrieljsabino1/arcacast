//! Identidade local: chave ed25519 gerada na máquina (= EndpointId do iroh).

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use iroh::SecretKey;

/// Pasta de dados do ArcaCast (%APPDATA%\ArcaCast).
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("ArcaCast")
}

/// Carrega a chave de `path` ou cria uma nova.
pub fn load_or_create(path: &Path) -> Result<SecretKey> {
    if path.exists() {
        let bytes = std::fs::read(path).with_context(|| format!("lendo {}", path.display()))?;
        let Ok(arr): Result<[u8; 32], _> = bytes.as_slice().try_into() else {
            bail!("arquivo de identidade corrompido: {}", path.display());
        };
        return Ok(SecretKey::from_bytes(&arr));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let key = SecretKey::generate();
    std::fs::write(path, key.to_bytes())?;
    Ok(key)
}

/// Identidade padrão do usuário, ou um perfil nomeado (útil para testar dois nós na mesma máquina).
pub fn default_identity(profile: Option<&str>) -> Result<SecretKey> {
    let name = match profile {
        Some(p) => format!("identity-{p}.key"),
        None => "identity.key".into(),
    };
    load_or_create(&data_dir().join(name))
}
