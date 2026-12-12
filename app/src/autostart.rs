//! Starting with Windows.
//!
//! Uses the user's `Run` key: it needs no administrator rights and shows up in the “Startup” tab of
//! the Task Manager.

#[cfg(windows)]
mod system {
    use std::io;

    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "CraftShots";

    /// Command that starts the app hidden, in the tray.
    fn launch_command() -> Option<String> {
        let exe = std::env::current_exe().ok()?;
        Some(format!("\"{}\" --hidden", exe.display()))
    }

    fn registered(name: &str) -> Option<String> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN).ok()?.get_value::<String, _>(name).ok()
    }

    /// The Task Manager can disable an entry without deleting it.
    fn disabled_by_windows(name: &str) -> bool {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(APPROVED)
            .and_then(|k| k.get_raw_value(name))
            .map(|v| v.bytes.first().is_some_and(|b| b & 1 == 1))
            .unwrap_or(false)
    }

    pub fn enabled() -> bool {
        registered(NAME).is_some() && !disabled_by_windows(NAME)
    }

    pub fn set(enable: bool) -> io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (run, _) = hkcu.create_subkey(RUN)?;
        if enable {
            let launch_command = launch_command().ok_or_else(|| io::Error::other("cannot tell where the program is"))?;
            run.set_value(NAME, &launch_command)?;
            if let Ok(approved) = hkcu.open_subkey_with_flags(APPROVED, KEY_READ | KEY_SET_VALUE) {
                let _ = approved.delete_value(NAME);
            }
            Ok(())
        } else {
            match run.delete_value(NAME) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        }
    }

    /// If the user moved the `.exe`, fixes the registered path.
    pub fn repair() {
        if let (Some(current), Some(expected)) = (registered(NAME), launch_command()) {
            if !current.eq_ignore_ascii_case(&expected) {
                let _ = set(true);
            }
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::io;

    pub fn enabled() -> bool {
        false
    }

    pub fn set(_enable: bool) -> io::Result<()> {
        Err(io::Error::other("starting automatically is only available on Windows"))
    }

    pub fn repair() {}
}

/// With this environment variable the app neither reads nor touches the Windows startup entry. It
/// is for tests: they run the app on made-up folders, but the Windows registry is the same one a
/// real installation uses.
const NO_AUTOSTART: &str = "CRAFTSHOTS_NO_AUTOSTART";

fn suppressed() -> bool {
    std::env::var_os(NO_AUTOSTART).is_some()
}

pub fn enabled() -> bool {
    !suppressed() && system::enabled()
}

pub fn set(enable: bool) -> std::io::Result<()> {
    if suppressed() {
        return Ok(());
    }
    system::set(enable)
}

/// If the user moved the `.exe`, fixes the registered path.
pub fn repair() {
    if !suppressed() {
        system::repair();
    }
}
