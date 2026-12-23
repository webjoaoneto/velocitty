//! Persisted workspace AI session history (workspace_sessions.json).

use std::cmp::Reverse;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::ai_contexts::AgentProfile;
use crate::config::{atomic_write_json, state_dir};
use crate::palette::CustomColor;
use crate::shell::quote_shell_path;

static SESSION_ID_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSessionRecord {
    pub id: String,
    pub context_id: String,
    pub context_path: String,
    pub cwd: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtopic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_profile: Option<AgentProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session_id: Option<String>,
    #[serde(default)]
    pub created_at_ms: u64,
    #[serde(default)]
    pub last_active_at_ms: u64,
}

impl WorkspaceSessionRecord {
    pub fn display_title(&self) -> &str {
        self.custom_title
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.title)
    }

    pub fn parsed_color(&self) -> Option<CustomColor> {
        self.color.as_deref().and_then(CustomColor::from_name)
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn normalize_subtopic(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub fn build_resume_command(
    agent: Option<AgentProfile>,
    agent_session_id: Option<&str>,
    fork: bool,
) -> Option<String> {
    let trimmed_id = agent_session_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.chars().any(|c| c.is_control()));

    match (agent?, trimmed_id) {
        (AgentProfile::Claude, Some(id)) => {
            let quoted = quote_shell_path(Path::new(id));
            if fork {
                Some(format!("claude --resume {quoted} --fork-session"))
            } else {
                Some(format!("claude --resume {quoted}"))
            }
        }
        (AgentProfile::Claude, None) => {
            if fork {
                Some("claude --continue --fork-session".to_string())
            } else {
                Some("claude --continue".to_string())
            }
        }
        (AgentProfile::Agy, Some(id)) => {
            let quoted = quote_shell_path(Path::new(id));
            Some(format!("agy --resume {quoted}"))
        }
        (AgentProfile::Agy, None) => Some("agy --continue".to_string()),
        (AgentProfile::Copilot, Some(id)) => {
            let quoted = quote_shell_path(Path::new(id));
            Some(format!("copilot --resume {quoted}"))
        }
        (AgentProfile::Copilot, None) => Some("copilot --continue".to_string()),
        (AgentProfile::OpenCode, Some(id)) => {
            let quoted = quote_shell_path(Path::new(id));
            Some(format!("opencode --standalone --session {quoted}"))
        }
        (AgentProfile::OpenCode, None) => Some("opencode --standalone --continue".to_string()),
    }
}

#[derive(Debug, Default)]
pub struct WorkspaceSessionsStore {
    path: Option<PathBuf>,
    pub sessions: Vec<WorkspaceSessionRecord>,
}

impl WorkspaceSessionsStore {
    pub fn generate_id() -> String {
        let seq = SESSION_ID_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("ws-{}-{seq}", now_ms())
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self::default()
    }

    #[cfg(not(test))]
    pub fn load() -> Self {
        Self::load_from(state_dir().join("workspace_sessions.json"))
    }

    #[cfg(test)]
    pub fn load() -> Self {
        // Keep test runs hermetic without reading/writing host user state.
        let _ = state_dir();
        Self::in_memory()
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut sessions: Vec<WorkspaceSessionRecord> = match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        sort_records(&mut sessions);
        Self {
            path: Some(path),
            sessions,
        }
    }

    pub fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let _ = atomic_write_json(path, &self.sessions);
    }

    pub fn get(&self, id: &str) -> Option<&WorkspaceSessionRecord> {
        self.sessions.iter().find(|s| s.id == id)
    }

    pub fn upsert(&mut self, mut rec: WorkspaceSessionRecord) {
        rec.subtopic = normalize_subtopic(rec.subtopic.as_deref());
        if let Some(existing) = self.sessions.iter_mut().find(|s| s.id == rec.id) {
            if rec.created_at_ms == 0 {
                rec.created_at_ms = existing.created_at_ms;
            }
            if rec.agent_profile.is_none() {
                rec.agent_profile = existing.agent_profile;
            }
            if rec.agent_session_id.is_none() {
                rec.agent_session_id = existing.agent_session_id.clone();
            }
            *existing = rec;
        } else {
            if rec.created_at_ms == 0 {
                rec.created_at_ms = now_ms();
            }
            if rec.last_active_at_ms == 0 {
                rec.last_active_at_ms = rec.created_at_ms;
            }
            self.sessions.push(rec);
        }
        sort_records(&mut self.sessions);
        self.save();
    }

    pub fn rename(
        &mut self,
        id: &str,
        custom_title: Option<String>,
        fallback_title: Option<String>,
    ) {
        if let Some(rec) = self.sessions.iter_mut().find(|s| s.id == id) {
            rec.custom_title = custom_title.and_then(|s| {
                let t = s.trim().to_string();
                (!t.is_empty()).then_some(t)
            });
            if let Some(t) = fallback_title
                && !t.trim().is_empty()
            {
                rec.title = t;
            }
            self.save();
        }
    }

    pub fn set_color(&mut self, id: &str, color: Option<CustomColor>) {
        if let Some(rec) = self.sessions.iter_mut().find(|s| s.id == id) {
            rec.color = color.map(|c| c.as_str().to_string());
            self.save();
        }
    }

    pub fn set_subtopic(&mut self, id: &str, subtopic: Option<String>) {
        if let Some(rec) = self.sessions.iter_mut().find(|s| s.id == id) {
            rec.subtopic = normalize_subtopic(subtopic.as_deref());
            self.save();
        }
    }

    pub fn toggle_pin(&mut self, id: &str) -> Option<bool> {
        let idx = self.sessions.iter().position(|s| s.id == id)?;
        let pinned = !self.sessions[idx].pinned;
        self.sessions[idx].pinned = pinned;
        sort_records(&mut self.sessions);
        self.save();
        Some(pinned)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let prev = self.sessions.len();
        self.sessions.retain(|s| s.id != id);
        if self.sessions.len() != prev {
            self.save();
            true
        } else {
            false
        }
    }

    pub fn remove_dormant_for_context(
        &mut self,
        context_id: &str,
        active_ids: &HashSet<String>,
    ) -> usize {
        let prev = self.sessions.len();
        self.sessions
            .retain(|s| s.context_id != context_id || active_ids.contains(&s.id));
        let removed = prev.saturating_sub(self.sessions.len());
        if removed > 0 {
            self.save();
        }
        removed
    }

    pub fn for_context(&self, context_id: &str) -> Vec<&WorkspaceSessionRecord> {
        self.sessions
            .iter()
            .filter(|s| s.context_id == context_id)
            .collect()
    }

    pub fn subtopics_for_context(&self, context_id: &str) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut topics: Vec<String> = self
            .sessions
            .iter()
            .filter(|s| s.context_id == context_id)
            .filter_map(|s| normalize_subtopic(s.subtopic.as_deref()))
            .filter(|t| seen.insert(t.to_ascii_lowercase()))
            .collect();
        topics.sort_by_key(|a| a.to_ascii_lowercase());
        topics
    }
}

fn sort_records(sessions: &mut [WorkspaceSessionRecord]) {
    sessions.sort_by_key(|s| (!s.pinned, Reverse(s.last_active_at_ms)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store_path(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "velocitty-ws-sessions-{label}-{}-{}",
            std::process::id(),
            SESSION_ID_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("workspace_sessions.json")
    }

    fn make_record(id: &str, ctx: &str, last_active: u64) -> WorkspaceSessionRecord {
        WorkspaceSessionRecord {
            id: id.to_string(),
            context_id: ctx.to_string(),
            context_path: "/tmp/Workspace/Cloud-Hub".to_string(),
            cwd: "/tmp/Workspace/Cloud-Hub".to_string(),
            title: format!("Session {id}"),
            custom_title: None,
            color: None,
            pinned: false,
            subtopic: None,
            agent_profile: Some(AgentProfile::Claude),
            agent_session_id: None,
            created_at_ms: 100,
            last_active_at_ms: last_active,
        }
    }

    #[test]
    fn workspace_sessions_roundtrip_subtopics_sorting_and_delete() {
        let path = temp_store_path("roundtrip");
        let mut store = WorkspaceSessionsStore::load_from(path.clone());
        let mut s1 = make_record("s1", "ws:cloud", 1000);
        s1.subtopic = Some("  Kubernetes  ".to_string());
        let mut s2 = make_record("s2", "ws:cloud", 2000);
        s2.subtopic = Some("CI/CD".to_string());
        store.upsert(s1);
        store.upsert(s2);

        store.rename("s1", Some("Ingress Fix".to_string()), None);
        store.set_color("s1", Some(CustomColor::Green));
        assert_eq!(store.toggle_pin("s1"), Some(true));

        let reloaded = WorkspaceSessionsStore::load_from(path.clone());
        let list = reloaded.for_context("ws:cloud");
        assert_eq!(list.len(), 2);
        // Pinned s1 ranks first despite lower last_active_at_ms
        assert_eq!(list[0].id, "s1");
        assert_eq!(list[0].display_title(), "Ingress Fix");
        assert_eq!(list[0].parsed_color(), Some(CustomColor::Green));
        assert_eq!(list[0].subtopic.as_deref(), Some("Kubernetes"));
        assert_eq!(
            reloaded.subtopics_for_context("ws:cloud"),
            vec!["CI/CD".to_string(), "Kubernetes".to_string()]
        );

        let mut mutable = reloaded;
        mutable.set_subtopic("s1", Some("   ".to_string()));
        assert_eq!(mutable.get("s1").unwrap().subtopic, None);
        assert!(mutable.remove("s2"));
        assert_eq!(mutable.for_context("ws:cloud").len(), 1);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn build_resume_command_covers_claude_agy_copilot_fork_and_shell() {
        assert_eq!(
            build_resume_command(Some(AgentProfile::Claude), Some("abc-123"), false),
            Some("claude --resume 'abc-123'".to_string())
        );
        assert_eq!(
            build_resume_command(Some(AgentProfile::Claude), Some("abc-123"), true),
            Some("claude --resume 'abc-123' --fork-session".to_string())
        );
        assert_eq!(
            build_resume_command(Some(AgentProfile::Claude), None, false),
            Some("claude --continue".to_string())
        );
        assert_eq!(
            build_resume_command(Some(AgentProfile::Agy), Some("conv-9"), false),
            Some("agy --resume 'conv-9'".to_string())
        );
        assert_eq!(
            build_resume_command(Some(AgentProfile::Copilot), Some("ses-7"), false),
            Some("copilot --resume 'ses-7'".to_string())
        );
        assert_eq!(
            build_resume_command(Some(AgentProfile::OpenCode), Some("ses_abc"), false),
            Some("opencode --standalone --session 'ses_abc'".to_string())
        );
        assert_eq!(
            build_resume_command(Some(AgentProfile::OpenCode), None, false),
            Some("opencode --standalone --continue".to_string())
        );
        assert_eq!(build_resume_command(None, Some("ignored"), false), None);
    }

    #[test]
    fn remove_dormant_for_context_preserves_live_sessions() {
        let mut store = WorkspaceSessionsStore::in_memory();
        store.upsert(make_record("live1", "ws:cloud", 10));
        store.upsert(make_record("dormant1", "ws:cloud", 20));
        store.upsert(make_record("other1", "ws:platform", 30));

        let active: HashSet<String> = ["live1".to_string()].into_iter().collect();
        let removed = store.remove_dormant_for_context("ws:cloud", &active);
        assert_eq!(removed, 1);
        assert!(store.get("live1").is_some());
        assert!(store.get("dormant1").is_none());
        assert!(store.get("other1").is_some());
    }
}
