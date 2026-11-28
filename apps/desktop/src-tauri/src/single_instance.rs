//! Trava de instância única no Windows via Kernel Mutex + Event nomeados.
//!
//! Impede que múltiplos `arcacast.exe` se acumulem na bandeja do Windows: se o usuário abrir
//! o atalho novamente enquanto o app estiver oculto na bandeja, a nova cópia sinaliza o evento
//! para restaurar/focar a janela já aberta e encerra imediatamente (< 1 ms).
//! Respeita `ARCA_PROFILE` para continuar permitindo múltiplas instâncias isoladas em testes de dev.

use tauri::AppHandle;
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE};

struct RawHandle(HANDLE);
unsafe impl Send for RawHandle {}
unsafe impl Sync for RawHandle {}

pub struct SingleInstanceGuard {
    mutex: RawHandle,
    wake_event: RawHandle,
}

impl SingleInstanceGuard {
    /// Tenta assumir como instância única. Se já houver outra rodando neste perfil, acorda-a e devolve `None`.
    pub fn acquire_or_wake_existing() -> Option<Self> {
        let profile = std::env::var("ARCA_PROFILE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "default".into());
        let clean: String = profile.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        let mutex_name = HSTRING::from(format!("Local\\ArcaCast_SingleInstance_Mutex_{clean}"));
        let event_name = HSTRING::from(format!("Local\\ArcaCast_SingleInstance_Wake_{clean}"));

        unsafe {
            let Ok(wake_event) = CreateEventW(None, false, false, &event_name) else {
                return None;
            };
            let Ok(mutex) = CreateMutexW(None, false, &mutex_name) else {
                let _ = CloseHandle(wake_event);
                return None;
            };
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = SetEvent(wake_event);
                let _ = CloseHandle(mutex);
                let _ = CloseHandle(wake_event);
                return None;
            }
            Some(Self { mutex: RawHandle(mutex), wake_event: RawHandle(wake_event) })
        }
    }

    /// Inicia a thread que escuta pedidos de reabertura vindos de cliques futuros no executável/atalho.
    pub fn spawn_wakeup_listener(self, app: AppHandle) {
        let _ = std::thread::Builder::new().name("arca-single-instance".into()).spawn(move || {
            // Mantém `self.mutex` vivo durante toda a execução do processo.
            let _keep_mutex = &self.mutex;
            loop {
                let wait = unsafe { WaitForSingleObject(self.wake_event.0, INFINITE) };
                if wait == WAIT_OBJECT_0 {
                    crate::tray::show_main(&app);
                } else {
                    break;
                }
            }
        });
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.wake_event.0);
            let _ = CloseHandle(self.mutex.0);
        }
    }
}
