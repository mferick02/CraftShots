//! Small helpers shared by the background process and the window.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

/// Takes a lock even if another thread failed while holding it: the data it protects is still good.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Opens a folder in the file explorer.
pub fn open_folder(folder: &Path) {
    let _ = std::fs::create_dir_all(folder);
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    let _ = std::process::Command::new(program).arg(folder).spawn();
}

/// Opens the explorer with a file already selected.
pub fn show_in_folder(file: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // `explorer` does not understand the quotes `arg` would put around the whole thing.
        let _ = std::process::Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", file.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    if let Some(folder) = file.parent() {
        open_folder(folder);
    }
}

/// Size of a file: `850 KB`, `1.6 MB`.
pub fn file_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let bytes = bytes as f64;
    if bytes >= MB {
        format!("{:.1} MB", bytes / MB)
    } else {
        format!("{:.0} KB", (bytes / 1024.0).ceil())
    }
}

/// Writes a number with thousands separators: `1,123`.
pub fn number(n: usize) -> String {
    let digits = n.to_string();
    let mut output = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            output.push(',');
        }
        output.push(c);
    }
    output
}

/// `1 screenshot` / `2 screenshots`.
pub fn screenshots(n: usize) -> String {
    if n == 1 { "1 screenshot".to_string() } else { format!("{} screenshots", number(n)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_sizes() {
        assert_eq!(file_size(1), "1 KB");
        assert_eq!(file_size(870_400), "850 KB");
        assert_eq!(file_size(1_677_722), "1.6 MB");
    }

    #[test]
    fn numbers_with_thousands_separators() {
        assert_eq!(number(0), "0");
        assert_eq!(number(999), "999");
        assert_eq!(number(1123), "1,123");
        assert_eq!(number(1234567), "1,234,567");
        assert_eq!(screenshots(1), "1 screenshot");
        assert_eq!(screenshots(1123), "1,123 screenshots");
    }
}
