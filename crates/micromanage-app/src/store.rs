//! Holds what the screens show. Indexing and every calculation run in core on
//! a background thread; the store only hands the results to the screens.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{Context, EventEmitter};
use micromanage_core::discovery::config_dir;
use micromanage_core::history;
use micromanage_core::index::{Index, default_index_path};
use micromanage_core::overview::{
    RunSummary, SessionSummary, StatusCounts, runs_list, signoff_list, status_counts,
};
use micromanage_core::prices::default_table;
use micromanage_core::version::VersionResolver;

use crate::settings::Settings;

/// Everything the screens read, built in one pass.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub signoff: Vec<SessionSummary>,
    pub runs: Vec<RunSummary>,
    pub counts: StatusCounts,
    /// One row per finished agent of every signed-off run (Agents screen).
    pub history: Vec<history::RunRow>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// The first read of the transcripts, with files done and found.
    Indexing {
        done: usize,
        total: usize,
    },
    /// No transcript in the folder searched.
    Empty,
    Failed(Failure),
    Ready,
}

/// Why the app cannot show anything. The detail is the underlying error.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    NoCacheDir,
    Index(String),
    SignOff(String),
}

pub struct Store {
    pub phase: Phase,
    /// The `projects` folder that is searched.
    pub folder: Option<PathBuf>,
    pub snapshot: Arc<Snapshot>,
    index: Option<Arc<Mutex<Index>>>,
    stop: Arc<AtomicBool>,
    busy: bool,
}

/// Sent when a new snapshot is in, so screens can rebuild their rows.
pub struct Changed;

impl EventEmitter<Changed> for Store {}

/// The OS cache directory, where the index lives.
fn cache_dir() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        env("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Caches"))
    } else {
        env("XDG_CACHE_HOME").or_else(|| env("HOME").map(|h| h.join(".cache")))
    }
}

pub fn home_dir() -> Option<PathBuf> {
    let key = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `CLAUDE_CONFIG_DIR/projects`, or `~/.claude/projects`.
fn projects_folder() -> Option<PathBuf> {
    let env = std::env::var_os("CLAUDE_CONFIG_DIR");
    config_dir(env.as_deref(), home_dir().as_deref()).map(|c| c.join("projects"))
}

type Outcome = Result<Option<Snapshot>, Failure>;

fn build(
    index: &Mutex<Index>,
    folder: &Path,
    update: bool,
    stop: &AtomicBool,
    done: &AtomicUsize,
    total: &AtomicUsize,
) -> Outcome {
    let e = |x: micromanage_core::index::IndexError| Failure::Index(x.to_string());
    let (sessions, awaiting) = {
        let mut idx = index.lock().map_err(|p| Failure::Index(p.to_string()))?;
        if update && folder.is_dir() {
            idx.update(folder, stop, &|p| {
                done.store(p.done, Ordering::Relaxed);
                total.store(p.total, Ordering::Relaxed);
            })
            .map_err(e)?;
        }
        if idx.counts().map_err(e)?.files == 0 {
            return Ok(None);
        }
        let awaiting: HashSet<String> = idx.awaiting_signoff().map_err(e)?.into_iter().collect();
        (idx.sessions().map_err(e)?, awaiting)
    };
    let rows = history::rows(&sessions, &mut VersionResolver::new(), &default_table());
    Ok(Some(Snapshot {
        signoff: signoff_list(&sessions, &awaiting),
        runs: runs_list(&sessions, &awaiting, &default_table()),
        counts: status_counts(&sessions, &awaiting, &rows),
        history: rows,
    }))
}

impl Store {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let folder = Settings::get(cx).folder.clone().or_else(projects_folder);
        let index = cache_dir()
            .map(|c| default_index_path(&c))
            .ok_or(Failure::NoCacheDir)
            .and_then(|p| Index::open(&p).map_err(|e| Failure::Index(e.to_string())));
        let (phase, index) = match index {
            Ok(i) => (
                Phase::Indexing { done: 0, total: 0 },
                Some(Arc::new(Mutex::new(i))),
            ),
            Err(e) => (Phase::Failed(e), None),
        };
        let mut store = Store {
            phase,
            folder,
            snapshot: Arc::new(Snapshot::default()),
            index,
            stop: Arc::new(AtomicBool::new(false)),
            busy: false,
        };
        store.refresh(true, cx);
        store
    }

    /// Reads changed files when `update`, then rebuilds the snapshot. The old
    /// snapshot stays on screen until the new one is in.
    pub fn refresh(&mut self, update: bool, cx: &mut Context<Self>) {
        let Some(index) = self.index.clone() else {
            return;
        };
        let Some(folder) = self.folder.clone() else {
            self.phase = Phase::Empty;
            return;
        };
        if self.busy {
            return;
        }
        self.busy = true;
        self.stop.store(false, Ordering::Relaxed);
        let stop = self.stop.clone();
        let done = Arc::new(AtomicUsize::new(0));
        let total = Arc::new(AtomicUsize::new(0));
        let result: Arc<Mutex<Option<Outcome>>> = Arc::new(Mutex::new(None));
        {
            let (done, total, result) = (done.clone(), total.clone(), result.clone());
            std::thread::spawn(move || {
                let out = build(&index, &folder, update, &stop, &done, &total);
                if let Ok(mut r) = result.lock() {
                    *r = Some(out);
                }
            });
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let out = result.lock().ok().and_then(|mut r| r.take());
                let keep_going = this
                    .update(cx, |s, cx| {
                        match out {
                            None => {
                                if matches!(s.phase, Phase::Indexing { .. }) {
                                    s.phase = Phase::Indexing {
                                        done: done.load(Ordering::Relaxed),
                                        total: total.load(Ordering::Relaxed),
                                    };
                                    cx.notify();
                                }
                                return true;
                            }
                            Some(Ok(Some(snap))) => {
                                s.snapshot = Arc::new(snap);
                                s.phase = Phase::Ready;
                            }
                            Some(Ok(None)) => s.phase = Phase::Empty,
                            Some(Err(e)) => s.phase = Phase::Failed(e),
                        }
                        s.busy = false;
                        cx.emit(Changed);
                        cx.notify();
                        false
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads another transcript folder and remembers it.
    pub fn set_folder(&mut self, picked: &Path, cx: &mut Context<Self>) {
        let folder = crate::settings::projects_dir(picked);
        Settings::update(cx, |s| s.folder = Some(folder.clone()));
        self.folder = Some(folder);
        self.phase = Phase::Indexing { done: 0, total: 0 };
        self.snapshot = Arc::new(Snapshot::default());
        cx.emit(Changed);
        cx.notify();
        self.refresh(true, cx);
    }

    /// Asks for a folder, then reads it.
    pub fn choose_folder(this: gpui::Entity<Store>, cx: &mut gpui::App) {
        let picked = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |cx| {
            if let Ok(Ok(Some(paths))) = picked.await
                && let Some(p) = paths.into_iter().next()
            {
                this.update(cx, |s, cx| s.set_folder(&p, cx));
            }
        })
        .detach();
    }

    /// The index, for screens that read one session on their own.
    pub fn index(&self) -> Option<Arc<Mutex<Index>>> {
        self.index.clone()
    }

    /// Ends indexing after the file being written (D-8). Files already read
    /// are kept.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The user's sign-off. Only the user decides a session is finished.
    pub fn mark_finished(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let Some(index) = self.index.clone() else {
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let ok = index
            .lock()
            .map_err(|p| p.to_string())
            .and_then(|mut i| i.mark_finished(&ids, now).map_err(|e| e.to_string()));
        if let Err(detail) = ok {
            self.phase = Phase::Failed(Failure::SignOff(detail));
            cx.notify();
            return;
        }
        self.refresh(false, cx);
    }
}
