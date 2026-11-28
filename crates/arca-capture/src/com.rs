use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// Inicializa COM (MTA) na thread atual e desinicializa no drop.
pub struct ComGuard(bool);

impl ComGuard {
    pub fn mta() -> Self {
        // S_FALSE (já inicializado) também conta como sucesso e exige CoUninitialize.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        ComGuard(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}
