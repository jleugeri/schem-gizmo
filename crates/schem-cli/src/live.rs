//! State shared between the MCP server and the browser editor it can host, so both work on the
//! same circuit and undo history. A version counter lets the editor notice outside changes, and
//! notes (stored in the circuit) let the user point at things for the MCP client to read.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use schem_layout::{Schematic, SessionHistory};

/// Annotations live in the circuit itself.
pub use schem_layout::Annotation;

pub struct LiveSession {
    history: Mutex<SessionHistory>,
    version: AtomicU64,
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

    /// Apply `f` to the notes of the current circuit as one undo step.
    fn edit_annotations<R>(&self, f: impl FnOnce(&mut Schematic) -> Option<R>) -> Option<R> {
        let before = self.current()?;
        let mut after = before.clone();
        let r = f(&mut after)?;
        if after.annotations != before.annotations {
            self.commit(before, after);
        }
        Some(r)
    }

    /// Pin a new note to the current circuit (its `id` is assigned here); `None` when no
    /// circuit is loaded.
    pub fn add_annotation(&self, mut note: Annotation) -> Option<Annotation> {
        self.edit_annotations(|s| {
            note.id = s.next_annotation_id();
            if note.author != "claude" {
                note.author = "user".into();
            }
            s.annotations.push(note.clone());
            Some(note)
        })
    }

    pub fn annotations(&self, include_resolved: bool) -> Vec<Annotation> {
        self.current()
            .map(|s| s.annotations)
            .unwrap_or_default()
            .into_iter()
            .filter(|n| include_resolved || !n.resolved)
            .collect()
    }

    /// Move a note, replace its text and/or set its default visibility / open state.
    pub fn update_annotation(
        &self,
        id: u64,
        gx: Option<i32>,
        gy: Option<i32>,
        text: Option<String>,
        visible: Option<bool>,
        active: Option<bool>,
    ) -> Option<Annotation> {
        self.edit_annotations(|s| {
            let n = s.annotation_mut(id)?;
            if let Some(x) = gx {
                n.gx = x;
            }
            if let Some(y) = gy {
                n.gy = y;
            }
            if let Some(t) = text.filter(|t| !t.trim().is_empty()) {
                n.text = t;
            }
            if let Some(v) = visible {
                n.visible = v;
            }
            if let Some(a) = active {
                n.active = a;
            }
            Some(n.clone())
        })
    }

    /// Delete one note.
    pub fn delete_annotation(&self, id: u64) -> bool {
        self.edit_annotations(|s| {
            let before = s.annotations.len();
            s.annotations.retain(|n| n.id != id);
            (s.annotations.len() != before).then_some(())
        })
        .is_some()
    }

    /// Delete notes by `author` ("claude" / "user"), or all of them when `None`. Returns the count.
    pub fn clear_annotations(&self, author: Option<&str>) -> usize {
        self.edit_annotations(|s| {
            let before = s.annotations.len();
            s.annotations
                .retain(|n| author.is_some_and(|a| n.author != a));
            Some(before - s.annotations.len())
        })
        .unwrap_or(0)
    }

    pub fn resolve_annotation(&self, id: u64, reply: Option<String>) -> bool {
        self.edit_annotations(|s| {
            let n = s.annotation_mut(id)?;
            n.resolved = true;
            n.reply = reply;
            Some(())
        })
        .is_some()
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
