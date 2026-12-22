//! What the user chose: the transcript folder, the theme and the pane sizes.
//! Kept in
//! `micromanage/settings.toml` in the OS config folder.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gpui::{App, Global};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Settings {
    /// The `projects` folder to read. `None` uses `CLAUDE_CONFIG_DIR` or `~/.claude`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    #[serde(default)]
    pub theme: ThemeChoice,
    /// Dragged separators, in pixels, by [`crate::pane::Split::key`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub panes: BTreeMap<String, f32>,
}

impl Global for Settings {}

/// `<config>/micromanage/settings.toml`.
pub(crate) fn path() -> Option<PathBuf> {
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let dir = if cfg!(windows) {
        env("APPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|h| h.join(".config")))
    };
    dir.map(|d| d.join("micromanage").join("settings.toml"))
}

impl Settings {
    /// The saved settings. A missing or unreadable file gives the defaults.
    pub fn load() -> Settings {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(p) = path() else {
            return Ok(());
        };
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(p, text)
    }

    pub fn get(cx: &App) -> &Settings {
        cx.global::<Settings>()
    }

    /// Changes the settings and saves them.
    pub fn update(cx: &mut App, f: impl FnOnce(&mut Settings)) {
        Settings::change(cx, f);
        Settings::persist(cx);
    }

    /// Changes the settings without saving them, for a drag in progress.
    pub fn change(cx: &mut App, f: impl FnOnce(&mut Settings)) {
        f(cx.global_mut::<Settings>());
    }

    /// Saves the settings as they are now.
    pub fn persist(cx: &App) {
        if let Err(e) = cx.global::<Settings>().save() {
            eprintln!("settings: {e}");
        }
    }
}

/// The folder a user picked: its `projects` folder when it has one (they
/// picked the Claude config folder), otherwise the folder itself.
pub fn projects_dir(picked: &Path) -> PathBuf {
    let inner = picked.join("projects");
    if inner.is_dir() {
        inner
    } else {
        picked.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_default() {
        let s = Settings {
            folder: Some(PathBuf::from("/x/projects")),
            theme: ThemeChoice::Light,
            panes: BTreeMap::from([("run_breakdown.tokens".to_string(), 312.5)]),
        };
        let text = toml::to_string_pretty(&s).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), s);
        assert_eq!(toml::from_str::<Settings>("").unwrap(), Settings::default());
    }

    #[test]
    fn picking_the_config_folder_uses_its_projects() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("projects")).unwrap();
        assert_eq!(projects_dir(dir.path()), dir.path().join("projects"));
        let other = tempfile::tempdir().unwrap();
        assert_eq!(projects_dir(other.path()), other.path());
    }
}
