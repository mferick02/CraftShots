//! Helpers to compare and clean up paths.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Returns the absolute, resolved path (without links or `\\?\` prefixes).
///
/// If the path does not exist yet, it resolves the closest ancestor that does and appends the rest,
/// so that the result does not change the day the folder is created.
pub fn normalize(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut rest: Vec<OsString> = Vec::new();
    let mut current: &Path = &absolute;
    loop {
        if let Ok(resolved) = dunce::canonicalize(current) {
            let mut r = resolved;
            for part in rest.iter().rev() {
                r.push(part);
            }
            return r;
        }
        match (current.parent(), current.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                current = parent;
            }
            _ => return absolute.components().collect(),
        }
    }
}

/// Text key to compare paths already normalized. On Windows it ignores case.
pub fn key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('/', "\\").trim_end_matches('\\').to_lowercase()
    } else {
        text.trim_end_matches('/').to_string()
    }
}

/// Whether `path` is `base` or is inside it (both normalized).
pub fn is_within(path: &Path, base: &Path) -> bool {
    let r = key(path);
    let b = key(base);
    if r == b {
        return true;
    }
    let sep = if cfg!(windows) { '\\' } else { '/' };
    r.starts_with(&b) && r[b.len()..].starts_with(sep)
}

/// Folders of this computer that OneDrive keeps in sync with the cloud.
pub fn cloud_roots() -> Vec<PathBuf> {
    ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
        .iter()
        .filter_map(std::env::var_os)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// Whether `path` is in a folder that syncs with the cloud.
pub fn in_cloud(path: &Path) -> bool {
    is_within_any(path, &cloud_roots())
}

/// Whether `path` is one of the `bases` or is inside one of them.
pub fn is_within_any(path: &Path, bases: &[PathBuf]) -> bool {
    bases.iter().any(|base| is_within(path, base))
}

/// Removes from a name the characters Windows does not allow in files.
pub fn safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let clean = clean.trim().trim_end_matches('.').trim();
    let short: String = clean.chars().take(48).collect();
    let short = short.trim().to_string();
    if short.is_empty() { "instance".to_string() } else { short }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_folders_that_do_not_exist_yet() {
        let tmp = tempfile::tempdir().unwrap();
        let base = normalize(tmp.path());
        let future = tmp.path().join("game").join("screenshots");
        assert_eq!(normalize(&future), base.join("game").join("screenshots"));
        std::fs::create_dir_all(&future).unwrap();
        assert_eq!(normalize(&future), base.join("game").join("screenshots"));
    }

    #[test]
    fn is_within_does_not_confuse_prefixes() {
        let a = Path::new(if cfg!(windows) { "C:\\photos\\mc" } else { "/photos/mc" });
        let b = Path::new(if cfg!(windows) { "C:\\photos\\mc2" } else { "/photos/mc2" });
        let child = a.join("x");
        assert!(is_within(&child, a));
        assert!(is_within(a, a));
        assert!(!is_within(b, a));
    }

    #[test]
    fn recognizes_folders_inside_the_cloud() {
        let root = PathBuf::from(if cfg!(windows) { "C:\\Users\\Anna\\OneDrive" } else { "/home/anna/OneDrive" });
        let other =
            Path::new(if cfg!(windows) { "C:\\Users\\Anna\\OneDrive old\\x" } else { "/home/anna/OneDrive old/x" });
        assert!(is_within_any(&root.join("Pictures").join("Minecraft"), std::slice::from_ref(&root)));
        assert!(!is_within_any(other, std::slice::from_ref(&root)));
        assert!(!is_within_any(&root, &[]));
    }

    #[test]
    fn safe_name_cleans_characters() {
        assert_eq!(safe_name("Fabric: 1.21/x?"), "Fabric_ 1.21_x_");
        assert_eq!(safe_name("  ..  "), "instance");
    }
}
