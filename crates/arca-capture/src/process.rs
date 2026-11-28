//! Utilitários de processo: snapshot, nome do executável e raiz da árvore.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

#[derive(Debug, Clone)]
pub struct ProcEntry {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
}

/// Foto instantânea da tabela de processos.
pub struct ProcessTable {
    by_pid: HashMap<u32, ProcEntry>,
}

impl ProcessTable {
    /// Devolve uma tabela em cache por até 2,5 s (evita varrer o kernel em polling de medidores de áudio).
    pub fn cached() -> Result<Arc<Self>> {
        static CACHE: OnceLock<Mutex<Option<(Instant, Arc<ProcessTable>)>>> = OnceLock::new();
        let m = CACHE.get_or_init(|| Mutex::new(None));
        {
            let g = m.lock().unwrap();
            if let Some((t, tbl)) = &*g {
                if t.elapsed() < Duration::from_millis(2500) {
                    return Ok(tbl.clone());
                }
            }
        }
        let fresh = Arc::new(Self::snapshot()?);
        *m.lock().unwrap() = Some((Instant::now(), fresh.clone()));
        Ok(fresh)
    }

    pub fn snapshot() -> Result<Self> {
        let mut by_pid = HashMap::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
            let mut e = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut e).is_ok() {
                loop {
                    let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                    let exe = String::from_utf16_lossy(&e.szExeFile[..len]);
                    by_pid.insert(
                        e.th32ProcessID,
                        ProcEntry { pid: e.th32ProcessID, parent: e.th32ParentProcessID, exe },
                    );
                    if Process32NextW(snap, &mut e).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        Ok(Self { by_pid })
    }

    pub fn get(&self, pid: u32) -> Option<&ProcEntry> {
        self.by_pid.get(&pid)
    }

    /// `pid` é `ancestor` ou descende dele (ex.: o WebView2 do próprio ArcaCast).
    pub fn descends_from(&self, pid: u32, ancestor: u32) -> bool {
        let mut cur = pid;
        for _ in 0..32 {
            if cur == ancestor {
                return true;
            }
            match self.by_pid.get(&cur) {
                Some(me) if me.parent != cur && me.parent != 0 => cur = me.parent,
                _ => return false,
            }
        }
        false
    }

    /// Sobe na árvore enquanto o pai tiver o mesmo executável.
    ///
    /// Ex.: o serviço de áudio do Chrome (`chrome.exe` utilitário) sobe até o
    /// `chrome.exe` principal, mas `League of Legends.exe` não sobe para o
    /// `LeagueClient.exe`, mantendo jogo e cliente separados.
    pub fn app_root(&self, pid: u32) -> u32 {
        let mut cur = pid;
        for _ in 0..32 {
            let Some(me) = self.by_pid.get(&cur) else { break };
            let Some(parent) = self.by_pid.get(&me.parent) else { break };
            if parent.pid == cur || !parent.exe.eq_ignore_ascii_case(&me.exe) {
                break;
            }
            cur = parent.pid;
        }
        cur
    }
}

/// Nome amigável a partir do executável ("chrome.exe" -> "chrome").
pub fn friendly_name(exe: &str) -> String {
    exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe).to_string()
}
