//! Garantiza que solo haya una copia de la app en marcha.
//!
//! Si el usuario la abre por segunda vez, la segunda copia le pide a la
//! primera que muestre la ventana y termina.

use std::path::Path;

#[cfg(windows)]
mod sistema {
    use std::hash::{Hash, Hasher};
    use std::path::Path;
    use std::ptr::null;

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE, SetEvent,
        WaitForSingleObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    pub struct Unica {
        _candado: HANDLE,
        evento: HANDLE,
    }

    /// Los nombres dependen de la carpeta de configuración, para que una
    /// copia de pruebas no choque con la de verdad.
    fn nombre(dir_config: &Path, sufijo: &str) -> Vec<u16> {
        nombre_de("CraftShots", dir_config, sufijo)
    }

    fn nombre_de(app: &str, dir_config: &Path, sufijo: &str) -> Vec<u16> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        dir_config.to_string_lossy().to_lowercase().hash(&mut h);
        format!("Local\\{app}-{:016x}-{sufijo}", h.finish()).encode_utf16().chain(Some(0)).collect()
    }

    /// Indica si sigue en marcha una copia de cuando la app se llamaba «Capturas MC».
    pub fn abierta_version_anterior(dir_config: &Path) -> bool {
        unsafe {
            let candado =
                OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, nombre_de("CapturasMC", dir_config, "instancia").as_ptr());
            if candado.is_null() {
                return false;
            }
            CloseHandle(candado);
            true
        }
    }

    impl Unica {
        /// Devuelve `None` si ya hay otra copia en marcha.
        pub fn tomar(dir_config: &Path) -> Option<Unica> {
            unsafe {
                let candado = CreateMutexW(null(), 0, nombre(dir_config, "instancia").as_ptr());
                if candado.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
                    return None;
                }
                let evento = CreateEventW(null(), 0, 0, nombre(dir_config, "mostrar").as_ptr());
                Some(Unica { _candado: candado, evento })
            }
        }

        /// Indica si otra copia pidió mostrar la ventana desde la última consulta.
        pub fn piden_ventana(&self) -> bool {
            !self.evento.is_null() && unsafe { WaitForSingleObject(self.evento, 0) } == WAIT_OBJECT_0
        }
    }

    /// Pide a la copia que ya está en marcha que muestre su ventana.
    pub fn pedir_ventana(dir_config: &Path) {
        unsafe {
            let evento = OpenEventW(EVENT_MODIFY_STATE, 0, nombre(dir_config, "mostrar").as_ptr());
            if !evento.is_null() {
                // Esta copia la abrió el usuario, así que puede ceder el primer plano.
                AllowSetForegroundWindow(ASFW_ANY);
                SetEvent(evento);
            }
        }
    }

    /// Deja que el proceso indicado ponga su ventana en primer plano.
    pub fn ceder_primer_plano(pid: u32) {
        unsafe {
            AllowSetForegroundWindow(pid);
        }
    }
}

#[cfg(not(windows))]
mod sistema {
    use std::path::Path;

    pub struct Unica;

    impl Unica {
        pub fn tomar(_dir_config: &Path) -> Option<Unica> {
            Some(Unica)
        }

        pub fn piden_ventana(&self) -> bool {
            false
        }
    }

    pub fn pedir_ventana(_dir_config: &Path) {}

    pub fn ceder_primer_plano(_pid: u32) {}

    pub fn abierta_version_anterior(_dir_config: &Path) -> bool {
        false
    }
}

pub use sistema::{Unica, abierta_version_anterior, ceder_primer_plano};

/// Pide a la copia que ya está en marcha que muestre su ventana.
pub fn pedir_ventana(dir_config: &Path) {
    sistema::pedir_ventana(dir_config);
}
