//! Persistence of custom tab entries.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::config::atomic_write_json;
#[cfg(not(test))]
use crate::config::state_dir;
use crate::palette::CustomColor;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomTabEntry {
    pub id: u64,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(default)]
    pub startup: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CustomTabSnapshot {
    pub cwd: String,
    pub title: Option<String>,
    pub color: Option<String>,
    pub run: Option<String>,
    pub startup: bool,
}

impl CustomTabEntry {
    pub fn custom_color(&self) -> Option<CustomColor> {
        self.color.as_deref().and_then(CustomColor::from_name)
    }

    pub fn display_title(&self) -> String {
        if let Some(title) = self.title.as_deref().filter(|t| !t.trim().is_empty()) {
            return title.to_string();
        }
        std::path::Path::new(&self.cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| self.cwd.clone())
    }
}

pub struct CustomTabsStore {
    pub entries: Vec<CustomTabEntry>,
    next_id: u64,
    path: PathBuf,
}

impl CustomTabsStore {
    #[cfg(not(test))]
    pub fn load() -> Self {
        Self::load_from(state_dir().join("tabs.json"))
    }

    #[cfg(test)]
    pub fn load() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
            path: PathBuf::new(),
        }
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut entries = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<RawTabEntry>>(&raw).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|e| !e.cwd.trim().is_empty())
            .enumerate()
            .map(|(idx, e)| CustomTabEntry {
                id: (idx + 1) as u64,
                cwd: e.cwd,
                title: e.title.filter(|s| !s.trim().is_empty()),
                color: e
                    .color
                    .filter(|c| CustomColor::from_name(c).is_some())
                    .map(|c| c.to_ascii_lowercase()),
                run: e.run.filter(|s| !s.trim().is_empty()),
                startup: e.startup,
            })
            .collect::<Vec<_>>();
        let next_id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        // Deduplicate any accidental invalid colors already filtered above
        for entry in &mut entries {
            if let Some(color) = entry.color.as_deref()
                && CustomColor::from_name(color).is_none()
            {
                entry.color = None;
            }
        }
        Self {
            entries,
            next_id,
            path,
        }
    }

    pub fn save(&self) {
        if self.path.as_os_str().is_empty() {
            return;
        }
        let raw: Vec<RawTabEntry> = self
            .entries
            .iter()
            .map(|e| RawTabEntry {
                cwd: e.cwd.clone(),
                title: e.title.clone(),
                color: e.color.clone(),
                run: e.run.clone(),
                startup: e.startup,
            })
            .collect();
        let _ = atomic_write_json(&self.path, &raw);
    }

    pub fn save_open(&mut self, id: Option<u64>, snapshot: CustomTabSnapshot) -> u64 {
        if let Some(id) = id
            && let Some(entry) = self.entries.iter_mut().find(|e| e.id == id)
        {
            entry.cwd = snapshot.cwd;
            entry.title = snapshot.title;
            entry.color = snapshot.color;
            entry.run = snapshot.run;
            entry.startup = snapshot.startup;
            self.save();
            return id;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.entries.insert(
            0,
            CustomTabEntry {
                id,
                cwd: snapshot.cwd,
                title: snapshot.title,
                color: snapshot.color,
                run: snapshot.run,
                startup: snapshot.startup,
            },
        );
        self.save();
        id
    }

    pub fn close(&mut self, id: Option<u64>, snapshot: CustomTabSnapshot) {
        let _ = self.save_open(id, snapshot);
    }

    pub fn move_entry(&mut self, id: u64, to_index: usize) {
        let Some(from_index) = self.entries.iter().position(|e| e.id == id) else {
            return;
        };
        let entry = self.entries.remove(from_index);
        let bounded = to_index.min(self.entries.len());
        self.entries.insert(bounded, entry);
        self.save();
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(pos) = self.entries.iter().position(|e| e.id == id) {
            self.entries.remove(pos);
            self.save();
        }
    }

    pub fn set_startup(&mut self, id: u64, startup: bool) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) {
            entry.startup = startup;
            self.save();
        }
    }
}

#[derive(Serialize, Deserialize)]
struct RawTabEntry {
    cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<String>,
    #[serde(default)]
    startup: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_tabs_roundtrip_and_reorder() {
        let dir = std::env::temp_dir().join(format!("velocitty-test-{}", std::process::id()));
        let path = dir.join("tabs.json");
        let _ = fs::remove_dir_all(&dir);

        let mut store = CustomTabsStore::load_from(path.clone());
        let id1 = store.save_open(
            None,
            CustomTabSnapshot {
                cwd: "/tmp".into(),
                title: Some("Build".into()),
                color: Some("blue".into()),
                run: Some("cargo check".into()),
                startup: true,
            },
        );
        let id2 = store.save_open(
            None,
            CustomTabSnapshot {
                cwd: "/var".into(),
                title: None,
                color: None,
                run: None,
                startup: false,
            },
        );
        assert_eq!(store.entries[0].id, id2);
        assert_eq!(store.entries[1].id, id1);

        store.move_entry(id1, 0);
        assert_eq!(store.entries[0].id, id1);

        let reloaded = CustomTabsStore::load_from(path);
        assert_eq!(reloaded.entries.len(), 2);
        assert_eq!(reloaded.entries[0].title.as_deref(), Some("Build"));
        assert!(reloaded.entries[0].startup);

        let _ = fs::remove_dir_all(&dir);
    }
}
