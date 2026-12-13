//! Ledger of the screenshots already collected.
//!
//! It avoids copying the same file twice and keeps a screenshot the user deleted from the library
//! folder from coming back.

use std::collections::HashMap;
use std::fs::Metadata;
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::config::write_atomic;
use crate::paths;

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Ledger {
    /// Destination folder these entries belong to. If the user changes folder, the ledger starts
    /// from scratch.
    pub destination: String,
    /// Source file (path, size and date) → name it was given in the destination.
    pub imported: HashMap<String, String>,
}

impl Ledger {
    pub fn load(file: &Path) -> Ledger {
        std::fs::read_to_string(file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        let text = serde_json::to_string(self).map_err(io::Error::other)?;
        write_atomic(file, text.as_bytes())
    }

    /// Identifies a source file by its path, size and modification date: if the file is replaced by
    /// another, it counts as new.
    pub fn key(file: &Path, meta: &Metadata) -> String {
        format!("{}|{}|{}", paths::key(file), meta.len(), seconds(meta))
    }

    /// The path of the source file in one of those keys, as [`paths::key`] writes it.
    pub fn path(key: &str) -> Option<&str> {
        key.rsplitn(3, '|').nth(2)
    }
}

/// Modification date in seconds since 1970 (0 if it cannot be read).
pub fn seconds(meta: &Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
