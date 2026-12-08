//! State shared between the MCP server and the browser editor it can host, so both work on the
//! same circuit and undo history. A version counter lets the editor notice outside changes, and
//! review notes let the user point at things in the editor for the MCP client to read.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use schem_layout::{Schematic, SessionHistory};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReviewNote {
    pub id: u64,
    /// Grid point the note was dropped at.
    pub gx: i32,
    pub gy: i32,
    /// Element under the click (component / net / pin id), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub text: String,
    #[serde(default)]
    pub resolved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
}

pub struct LiveSession {
    history: Mutex<SessionHistory>,
    version: AtomicU64,
    notes: Mutex<Vec<ReviewNote>>,
    next_note: AtomicU64,
    /// Shared signal/probe values (`v(x)`, `state(Mn:switch)`, ...) synced with the editor.
    values: Mutex<BTreeMap<String, f32>>,
    values_version: AtomicU64,
    preview_mode: AtomicBool,
    caption: Mutex<Option<String>>,
    /// Port of the editor hosted by this process, once started.
    pub editor_port: Mutex<Option<u16>>,
}

impl Default for LiveSession {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveSession {
    pub fn new() -> Self {
        Self {
            history: Mutex::new(SessionHistory::new(64)),
            version: AtomicU64::new(0),
            notes: Mutex::new(Vec::new()),
            next_note: AtomicU64::new(1),
            values: Mutex::new(BTreeMap::new()),
            values_version: AtomicU64::new(0),
            preview_mode: AtomicBool::new(false),
            caption: Mutex::new(None),
            editor_port: Mutex::new(None),
        }
    }

    /// Read access to the history (do not mutate through this; use the methods below).
    pub fn history(&self) -> MutexGuard<'_, SessionHistory> {
        self.history.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::SeqCst)
    }

    fn bump(&self) -> u64 {
        self.version.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn current(&self) -> Option<Schematic> {
        self.history().current.clone()
    }

    pub fn set_initial(&self, s: Schematic) -> u64 {
        self.history().set_initial(s);
        self.bump()
    }

    /// Record an edit (`before` → `after`) as one undo step.
    pub fn commit(&self, before: Schematic, after: Schematic) -> u64 {
        self.history().record_before_change(before, after);
        self.bump()
    }

    /// Replace the current circuit without an undo step (e.g. a reroute).
    pub fn replace(&self, s: Schematic) -> u64 {
        self.history().current = Some(s);
        self.bump()
    }

    pub fn undo(&self) -> Option<Schematic> {
        let r = self.history().undo();
        if r.is_some() {
            self.bump();
        }
        r
    }

    pub fn redo(&self) -> Option<Schematic> {
        let r = self.history().redo();
        if r.is_some() {
            self.bump();
        }
        r
    }

    pub fn add_note(&self, gx: i32, gy: i32, target: Option<String>, text: String) -> ReviewNote {
        let note = ReviewNote {
            id: self.next_note.fetch_add(1, Ordering::SeqCst),
            gx,
            gy,
            target,
            text,
            resolved: false,
            reply: None,
        };
        self.notes.lock().unwrap().push(note.clone());
        self.bump();
        note
    }

    pub fn notes(&self, include_resolved: bool) -> Vec<ReviewNote> {
        self.notes
            .lock()
            .unwrap()
            .iter()
            .filter(|n| include_resolved || !n.resolved)
            .cloned()
            .collect()
    }

    pub fn resolve_note(&self, id: u64, reply: Option<String>) -> bool {
        let mut notes = self.notes.lock().unwrap();
        let Some(n) = notes.iter_mut().find(|n| n.id == id) else {
            return false;
        };
        n.resolved = true;
        n.reply = reply;
        drop(notes);
        self.bump();
        true
    }

    pub fn values(&self) -> BTreeMap<String, f32> {
        self.values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn values_version(&self) -> u64 {
        self.values_version.load(Ordering::SeqCst)
    }

    fn bump_values(&self) -> u64 {
        self.values_version.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn set_values(&self, vals: BTreeMap<String, f32>, reset: bool) -> u64 {
        let mut cur = self.values.lock().unwrap_or_else(|e| e.into_inner());
        if reset {
            cur.clear();
        }
        cur.extend(vals);
        drop(cur);
        self.bump_values()
    }

    pub fn preview_mode(&self) -> bool {
        self.preview_mode.load(Ordering::SeqCst)
    }

    pub fn set_preview_mode(&self, on: bool) -> u64 {
        self.preview_mode.store(on, Ordering::SeqCst);
        self.bump_values()
    }

    pub fn caption(&self) -> Option<String> {
        self.caption
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_caption(&self, cap: Option<String>) -> u64 {
        let clean = cap.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        *self.caption.lock().unwrap_or_else(|e| e.into_inner()) = clean;
        self.bump_values()
    }
}
