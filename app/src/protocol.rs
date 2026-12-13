//! Messages between the background process and the window.
//!
//! The window is a separate process that only exists while it is open. The two talk with one line
//! of JSON per message: the background process writes to the window's standard input and reads its
//! standard output.

use std::io::{self, Write};

use craftshots_core::{Provenance, UiState};
use serde::{Deserialize, Serialize};

/// What the window asks the background process for.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// First setup: library folder, starting with Windows and looking for players.
    SetUp { destination: String, autostart: bool, find_players: bool },
    Destination { destination: String },
    SetOption { name: String, value: bool },
    Source { id: String, active: bool },
    Remove { id: String },
    Add { path: String },
    SyncNow,
    /// The window deleted or restored a screenshot in the library folder.
    Recount,
    /// Check a folder of hand-saved screenshots, without copying anything yet.
    Check { path: String },
    /// Copy the new screenshots of the checked folder.
    ConfirmImport,
    /// Cancel the check or dismiss its summary.
    CloseImport,
}

/// What the background process tells the window.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Message {
    State(Box<UiState>),
    /// Which instance each screenshot in the library folder came from.
    Provenance(Box<Provenance>),
    /// Something the user should know (an invalid folder, for example).
    Notice(String),
    /// Bring the window to the front.
    Focus,
}

/// Writes a message as one line of JSON.
pub fn write_to<T: Serialize>(output: &mut impl Write, message: &T) -> io::Result<()> {
    let mut line = serde_json::to_string(message).map_err(io::Error::other)?;
    line.push('\n');
    output.write_all(line.as_bytes())?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use craftshots_core::Instance;

    use super::*;

    #[test]
    fn messages_round_trip() {
        let requests = [
            Request::SetUp { destination: "C:\\Photos".into(), autostart: true, find_players: false },
            Request::Source { id: "c:\\x".into(), active: false },
            Request::SyncNow,
            Request::Recount,
            Request::Check { path: "C:\\Copies".into() },
            Request::ConfirmImport,
            Request::CloseImport,
        ];
        for request in requests {
            let mut bytes = Vec::new();
            write_to(&mut bytes, &request).unwrap();
            assert_eq!(bytes.iter().filter(|b| **b == b'\n').count(), 1);
            assert_eq!(serde_json::from_slice::<Request>(&bytes).unwrap(), request);
        }
        let mut provenance = Provenance::default();
        provenance.instances.push(Instance { name: "Farm".into(), launcher: "Prism Launcher".into() });
        provenance.screenshots.insert("2026-12-09_14.32.05.png".into(), 0);
        let messages = [
            Message::State(Box::default()),
            Message::Provenance(Box::new(provenance)),
            Message::Notice("It does not exist".into()),
            Message::Focus,
        ];
        for message in messages {
            let mut bytes = Vec::new();
            write_to(&mut bytes, &message).unwrap();
            assert_eq!(serde_json::from_slice::<Message>(&bytes).unwrap(), message);
        }
    }
}
