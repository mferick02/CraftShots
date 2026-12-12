//! Makes sure only one copy of the app is running.
//!
//! If the user opens it a second time, the second copy asks the first one to show its window and
//! exits.

use std::path::Path;

#[cfg(windows)]
mod system {
    use std::hash::{Hash, Hasher};
    use std::path::Path;
    use std::ptr::null;

    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, SetEvent, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    pub struct SingleInstance {
        _mutex: HANDLE,
        event: HANDLE,
    }

    /// The names depend on the configuration folder, so that a test copy does not clash with the
    /// real one.
    fn name(config_dir: &Path, suffix: &str) -> Vec<u16> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        config_dir.to_string_lossy().to_lowercase().hash(&mut h);
        format!("Local\\CraftShots-{:016x}-{suffix}", h.finish()).encode_utf16().chain(Some(0)).collect()
    }

    impl SingleInstance {
        /// Returns `None` if another copy is running already.
        pub fn acquire(config_dir: &Path) -> Option<SingleInstance> {
            unsafe {
                let mutex = CreateMutexW(null(), 0, name(config_dir, "instance").as_ptr());
                if mutex.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
                    return None;
                }
                let event = CreateEventW(null(), 0, 0, name(config_dir, "show").as_ptr());
                Some(SingleInstance { _mutex: mutex, event })
            }
        }

        /// Whether another copy asked to show the window since the last call.
        pub fn window_requested(&self) -> bool {
            !self.event.is_null() && unsafe { WaitForSingleObject(self.event, 0) } == WAIT_OBJECT_0
        }
    }

    /// Asks the copy that is already running to show its window.
    pub fn request_window(config_dir: &Path) {
        unsafe {
            let event = OpenEventW(EVENT_MODIFY_STATE, 0, name(config_dir, "show").as_ptr());
            if !event.is_null() {
                // The user opened this copy, so it may yield the foreground.
                AllowSetForegroundWindow(ASFW_ANY);
                SetEvent(event);
            }
        }
    }

    /// Lets the given process put its window in the foreground.
    pub fn yield_foreground(pid: u32) {
        unsafe {
            AllowSetForegroundWindow(pid);
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::path::Path;

    pub struct SingleInstance;

    impl SingleInstance {
        pub fn acquire(_config_dir: &Path) -> Option<SingleInstance> {
            Some(SingleInstance)
        }

        pub fn window_requested(&self) -> bool {
            false
        }
    }

    pub fn request_window(_config_dir: &Path) {}

    pub fn yield_foreground(_pid: u32) {}

}

pub use system::{SingleInstance, yield_foreground};

/// Asks the copy that is already running to show its window.
pub fn request_window(config_dir: &Path) {
    system::request_window(config_dir);
}
