//! Inicio automático con Windows.
//!
//! Usa la clave `Run` del usuario: no necesita permisos de administrador y
//! aparece en la pestaña «Inicio» del Administrador de tareas.

#[cfg(windows)]
mod sistema {
    use std::io;

    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APROBADAS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NOMBRE: &str = "CraftShots";
    const NOMBRE_ANTERIOR: &str = "CapturasMC";

    /// Orden que arranca la app oculta, en la bandeja.
    fn orden() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        Some(format!("\"{}\" --oculto", exe.display()))
    }

    fn registrada(nombre: &str) -> Option<String> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN).ok()?.get_value::<String, _>(nombre).ok()
    }

    /// El Administrador de tareas puede desactivar una entrada sin borrarla.
    fn desactivada_por_windows(nombre: &str) -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(APROBADAS)
            .and_then(|k| k.get_raw_value(nombre))
            .map(|v| v.bytes.first().is_some_and(|b| b & 1 == 1))
            .unwrap_or(false)
    }

    pub fn activo() -> bool {
        registrada(NOMBRE).is_some() && !desactivada_por_windows(NOMBRE)
    }

    pub fn fijar(activar: bool) -> io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (run, _) = hkcu.create_subkey(RUN)?;
        if activar {
            let orden = orden().ok_or_else(|| io::Error::other("no sé dónde está el programa"))?;
            run.set_value(NOMBRE, &orden)?;
            if let Ok(aprobadas) = hkcu.open_subkey_with_flags(APROBADAS, KEY_READ | KEY_SET_VALUE) {
                let _ = aprobadas.delete_value(NOMBRE);
            }
            Ok(())
        } else {
            match run.delete_value(NOMBRE) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        }
    }

    /// Si el usuario movió el `.exe`, corrige la ruta registrada. Si quien
    /// estaba registrada era la versión con el nombre anterior, la sustituye.
    pub fn reparar() {
        if registrada(NOMBRE_ANTERIOR).is_some() {
            if !desactivada_por_windows(NOMBRE_ANTERIOR) && fijar(true).is_err() {
                return;
            }
            if let Ok(run) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN, KEY_SET_VALUE) {
                let _ = run.delete_value(NOMBRE_ANTERIOR);
            }
        }
        if let (Some(actual), Some(esperada)) = (registrada(NOMBRE), orden()) {
            if !actual.eq_ignore_ascii_case(&esperada) {
                let _ = fijar(true);
            }
        }
    }
}

#[cfg(not(windows))]
mod sistema {
    use std::io;

    pub fn activo() -> bool {
        false
    }

    pub fn fijar(_activar: bool) -> io::Result<()> {
        Err(io::Error::other("el inicio automático solo está disponible en Windows"))
    }

    pub fn reparar() {}
}

/// Con esta variable de entorno la app ni lee ni toca el inicio con Windows.
/// Es para las pruebas: arrancan la app con carpetas de mentira, pero el
/// registro de Windows es el mismo que usa la instalación de verdad.
const SIN_AUTOINICIO: &str = "CRAFTSHOTS_SIN_AUTOINICIO";

fn anulado() -> bool {
    std::env::var_os(SIN_AUTOINICIO).is_some()
}

pub fn activo() -> bool {
    !anulado() && sistema::activo()
}

pub fn fijar(activar: bool) -> std::io::Result<()> {
    if anulado() {
        return Ok(());
    }
    sistema::fijar(activar)
}

/// Si el usuario movió el `.exe`, corrige la ruta registrada.
pub fn reparar() {
    if !anulado() {
        sistema::reparar();
    }
}
