//! Agent notes storage: one JSON file per profile, written atomically. Each note belongs to the agent
//! that wrote it; nothing here is ever shown to another agent. Runs on control connection threads, never on the
//! main thread.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use pw_protocol::notes::{Note, NoteSpec};
use serde::{Deserialize, Serialize};

const FILE: &str = "agent-notes.json";
/// Per agent; beyond this `notes.add` is refused.
pub const MAX_PER_AGENT: usize = 500;

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    next: u64,
    notes: Vec<(String, Note)>,
}

struct Store {
    path: PathBuf,
    data: Stored,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// Loads the profile's notes (a damaged file starts empty and is kept aside).
pub fn open(profile: &Path) {
    let path = profile.join(FILE);
    let data = match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            eprintln!("purowser: agent notes unreadable ({e}); starting empty");
            let _ = std::fs::rename(&path, profile.join(format!("{FILE}.damaged")));
            Stored::default()
        }),
        Err(_) => Stored::default(),
    };
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Store { path, data });
}

fn save(store: &Store) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(&store.data).map_err(std::io::Error::other)?;
    pw_core::session::write_file(&store.path, &bytes, false)
}

pub enum NoteError {
    NotFound,
    NotYours,
    Full,
    Io(std::io::Error),
}

fn with<R>(f: impl FnOnce(&mut Store) -> R) -> Option<R> {
    let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_mut().map(f)
}

/// `agent`'s notes, optionally only those whose scope covers `url`.
pub fn list(agent: &str, url: Option<&str>) -> Vec<Note> {
    with(|s| {
        s.data
            .notes
            .iter()
            .filter(|(a, n)| {
                a == agent
                    && url.is_none_or(|u| pw_protocol::notes::scope_matches(&n.spec.scope, u))
            })
            .map(|(_, n)| n.clone())
            .collect()
    })
    .unwrap_or_default()
}

pub fn add(agent: &str, spec: NoteSpec) -> Result<Note, NoteError> {
    with(|s| {
        if s.data.notes.iter().filter(|(a, _)| a == agent).count() >= MAX_PER_AGENT {
            return Err(NoteError::Full);
        }
        s.data.next += 1;
        let created = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let note = Note {
            id: format!("n{}", s.data.next),
            spec,
            created,
        };
        s.data.notes.push((agent.to_owned(), note.clone()));
        save(s).map_err(NoteError::Io)?;
        Ok(note)
    })
    .unwrap_or(Err(NoteError::NotFound))
}

pub fn update(agent: &str, id: &str, spec: NoteSpec) -> Result<Note, NoteError> {
    with(|s| {
        let (owner, note) = s
            .data
            .notes
            .iter_mut()
            .find(|(_, n)| n.id == id)
            .ok_or(NoteError::NotFound)?;
        if owner != agent {
            return Err(NoteError::NotYours);
        }
        note.spec = spec;
        let note = note.clone();
        save(s).map_err(NoteError::Io)?;
        Ok(note)
    })
    .unwrap_or(Err(NoteError::NotFound))
}

pub fn delete(agent: &str, id: &str) -> Result<(), NoteError> {
    with(|s| {
        let i = s
            .data
            .notes
            .iter()
            .position(|(_, n)| n.id == id)
            .ok_or(NoteError::NotFound)?;
        if s.data.notes[i].0 != agent {
            return Err(NoteError::NotYours);
        }
        s.data.notes.remove(i);
        save(s).map_err(NoteError::Io)
    })
    .unwrap_or(Err(NoteError::NotFound))
}
