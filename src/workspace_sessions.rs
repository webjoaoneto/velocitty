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

pub const OPEN_SESSION_MAX_AGE_MS: u64 = 24 * 60 * 60 * 1000;
pub const HISTORY_MAX_AGE_MS: u64 = 14 * 24 * 60 * 60 * 1000;
pub const HISTORY_MAX_COUNT: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionBucket {
    Open,
    Pinned,
    History,
}

pub fn classify_dormant_record(rec: &WorkspaceSessionRecord, now_ms: u64) -> SessionBucket {
    if rec.pinned {
        SessionBucket::Pinned
    } else if now_ms.saturating_sub(rec.last_active_at_ms) < OPEN_SESSION_MAX_AGE_MS {
        SessionBucket::Open
    } else {
        SessionBucket::History
    }
}

pub fn should_persist_closed_tab(
    agent_profile: Option<AgentProfile>,
    pinned: bool,
    custom_title: Option<&str>,
) -> bool {
    pinned || agent_profile.is_some() || custom_title.is_some_and(|s| !s.trim().is_empty())
}

pub fn is_live_tab_stale(
    last_active_at_ms: u64,
    now_ms: u64,
    is_busy: bool,
    pinned: bool,
    remaining_tabs: usize,
) -> bool {
    !pinned
        && !is_busy
        && remaining_tabs > 1
        && now_ms.saturating_sub(last_active_at_ms) >= OPEN_SESSION_MAX_AGE_MS
}

pub fn format_relative_age(last_active_at_ms: u64, now_ms: u64) -> String {
    let age_ms = now_ms.saturating_sub(last_active_at_ms);
    if age_ms < 60_000 {
        "<1m".to_string()
    } else if age_ms < 3_600_000 {
        format!("{}m", age_ms / 60_000)
    } else if age_ms < 86_400_000 {
        format!("{}h", age_ms / 3_600_000)
    } else {
        format!("{}d", age_ms / 86_400_000)
    }
}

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
        let mut backfilled = false;
        for rec in &mut sessions {
            if rec.last_active_at_ms == 0 && rec.created_at_ms > 0 {
                rec.last_active_at_ms = rec.created_at_ms;
                backfilled = true;
            }
        }
        let mut store = Self {
            path: Some(path),
            sessions,
        };
        let pruned = store.prune_history_inner(now_ms(), &HashSet::new(), None);
        sort_records(&mut store.sessions);
        if backfilled || pruned > 0 {
            store.save();
        }
        store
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
            if rec.created_at_ms == 0 {
                rec.created_at_ms = now_ms();
            }
            if rec.last_active_at_ms == 0 {
                rec.last_active_at_ms = existing.last_active_at_ms;
            }
            if rec.last_active_at_ms == 0 {
                rec.last_active_at_ms = rec.created_at_ms;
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

    pub fn prune_history(&mut self, now_ms: u64, active_live_ids: &HashSet<String>) -> usize {
        let removed = self.prune_history_inner(now_ms, active_live_ids, None);
        if removed > 0 {
            sort_records(&mut self.sessions);
            self.save();
        }
        removed
    }

    fn prune_history_inner(
        &mut self,
        now_ms: u64,
        active_live_ids: &HashSet<String>,
        protect_id: Option<&str>,
    ) -> usize {
        let mut keep_indices = HashSet::new();
        let mut history_candidates: Vec<(usize, u64)> = Vec::new();

        for (idx, rec) in self.sessions.iter().enumerate() {
            if rec.pinned
                || active_live_ids.contains(&rec.id)
                || protect_id == Some(rec.id.as_str())
                || classify_dormant_record(rec, now_ms) == SessionBucket::Open
            {
                keep_indices.insert(idx);
            } else if now_ms.saturating_sub(rec.last_active_at_ms) <= HISTORY_MAX_AGE_MS {
                history_candidates.push((idx, rec.last_active_at_ms));
            }
        }

        history_candidates.sort_by_key(|&(_, ts)| Reverse(ts));
        for (idx, _) in history_candidates.into_iter().take(HISTORY_MAX_COUNT) {
            keep_indices.insert(idx);
        }

        let prev = self.sessions.len();
        let mut idx = 0;
        self.sessions.retain(|_| {
            let keep = keep_indices.contains(&idx);
            idx += 1;
            keep
        });
        prev.saturating_sub(self.sessions.len())
    }

    pub fn clear_history(&mut self, now_ms: u64, active_live_ids: &HashSet<String>) -> usize {
        let prev = self.sessions.len();
        self.sessions.retain(|rec| {
            rec.pinned
                || active_live_ids.contains(&rec.id)
                || classify_dormant_record(rec, now_ms) != SessionBucket::History
        });
        let removed = prev.saturating_sub(self.sessions.len());
        if removed > 0 {
            self.save();
        }
        removed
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
        if !pinned {
            let rec = &self.sessions[idx];
            if !should_persist_closed_tab(rec.agent_profile, false, rec.custom_title.as_deref()) {
                self.sessions.remove(idx);
                self.save();
                return Some(false);
            }
        }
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

    pub fn all_pinned_subtopics(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut topics: Vec<String> = self
            .sessions
            .iter()
            .filter(|s| s.pinned)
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
        let now = now_ms();
        let mut store = WorkspaceSessionsStore::load_from(path.clone());
        let mut s1 = make_record("s1", "ws:cloud", now - 2_000);
        s1.subtopic = Some("  Kubernetes  ".to_string());
        let mut s2 = make_record("s2", "ws:cloud", now - 1_000);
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
        let now = now_ms();
        let mut store = WorkspaceSessionsStore::in_memory();
        store.upsert(make_record("live1", "ws:cloud", now - 3_000));
        store.upsert(make_record("dormant1", "ws:cloud", now - 2_000));
        store.upsert(make_record("other1", "ws:platform", now - 1_000));

        let active: HashSet<String> = ["live1".to_string()].into_iter().collect();
        let removed = store.remove_dormant_for_context("ws:cloud", &active);
        assert_eq!(removed, 1);
        assert!(store.get("live1").is_some());
        assert!(store.get("dormant1").is_none());
        assert!(store.get("other1").is_some());
    }

    #[test]
    fn classify_dormant_record_respects_boundaries_and_pinned() {
        let now = 200 * OPEN_SESSION_MAX_AGE_MS;

        let open = make_record("open", "ws:a", now - (OPEN_SESSION_MAX_AGE_MS - 1));
        assert_eq!(classify_dormant_record(&open, now), SessionBucket::Open);

        let history = make_record("hist", "ws:a", now - OPEN_SESSION_MAX_AGE_MS);
        assert_eq!(
            classify_dormant_record(&history, now),
            SessionBucket::History
        );

        let mut pinned = make_record("pin", "ws:a", now - 100 * OPEN_SESSION_MAX_AGE_MS);
        pinned.pinned = true;
        assert_eq!(classify_dormant_record(&pinned, now), SessionBucket::Pinned);
    }

    #[test]
    fn prune_history_evicts_expired_caps_count_and_preserves_protected() {
        let now = 30 * OPEN_SESSION_MAX_AGE_MS;
        let mut store = WorkspaceSessionsStore::in_memory();

        // Pinned >14d old
        let mut pinned_old = make_record("pinned-old", "ws:a", now - 20 * OPEN_SESSION_MAX_AGE_MS);
        pinned_old.pinned = true;
        pinned_old.subtopic = Some("Alpha".to_string());
        store.sessions.push(pinned_old);

        let mut pinned_other =
            make_record("pinned-other", "ws:b", now - 2 * OPEN_SESSION_MAX_AGE_MS);
        pinned_other.pinned = true;
        pinned_other.subtopic = Some("beta".to_string());
        store.sessions.push(pinned_other);

        // Live >14d old
        let live_old = make_record("live-old", "ws:a", now - 20 * OPEN_SESSION_MAX_AGE_MS);
        store.sessions.push(live_old);

        // Open (<24h)
        let open = make_record("open-1", "ws:a", now - 3_600_000);
        store.sessions.push(open);

        // Dormant history >14d old
        store.sessions.push(make_record(
            "expired-1",
            "ws:a",
            now - HISTORY_MAX_AGE_MS - 1,
        ));

        // 35 valid history records (2d..5d ago)
        for i in 0..35u64 {
            store.sessions.push(make_record(
                &format!("h-{i}"),
                "ws:a",
                now - 2 * OPEN_SESSION_MAX_AGE_MS - i * 60_000,
            ));
        }

        let live_ids: HashSet<String> = ["live-old".to_string()].into_iter().collect();
        let removed = store.prune_history(now, &live_ids);
        assert_eq!(removed, 6); // 1 expired + 5 oldest over HISTORY_MAX_COUNT

        assert!(store.get("pinned-old").is_some());
        assert!(store.get("pinned-other").is_some());
        assert!(store.get("live-old").is_some());
        assert!(store.get("open-1").is_some());
        assert!(store.get("expired-1").is_none());
        assert!(store.get("h-0").is_some());
        assert!(store.get("h-29").is_some());
        assert!(store.get("h-30").is_none());
        assert!(store.get("h-34").is_none());
        assert_eq!(
            store.all_pinned_subtopics(),
            vec!["Alpha".to_string(), "beta".to_string()]
        );
    }

    #[test]
    fn clear_history_removes_only_dormant_non_pinned_history() {
        let now = 30 * OPEN_SESSION_MAX_AGE_MS;
        let mut store = WorkspaceSessionsStore::in_memory();

        let mut pinned = make_record("pinned", "ws:a", now - 5 * OPEN_SESSION_MAX_AGE_MS);
        pinned.pinned = true;
        store.sessions.push(pinned);

        store
            .sessions
            .push(make_record("open", "ws:a", now - 1_000));
        store.sessions.push(make_record(
            "live-hist",
            "ws:a",
            now - 5 * OPEN_SESSION_MAX_AGE_MS,
        ));
        store.sessions.push(make_record(
            "dormant-hist",
            "ws:a",
            now - 5 * OPEN_SESSION_MAX_AGE_MS,
        ));

        let live_ids: HashSet<String> = ["live-hist".to_string()].into_iter().collect();
        let removed = store.clear_history(now, &live_ids);
        assert_eq!(removed, 1);
        assert!(store.get("pinned").is_some());
        assert!(store.get("open").is_some());
        assert!(store.get("live-hist").is_some());
        assert!(store.get("dormant-hist").is_none());
    }

    #[test]
    fn load_from_backfills_last_active_and_prunes_legacy_history() {
        let path = temp_store_path("backfill-prune");
        let now = now_ms();
        let mut legacy = Vec::new();

        let mut zero_ts = make_record("zero-ts", "ws:a", 0);
        zero_ts.created_at_ms = now - 3_600_000;
        legacy.push(zero_ts);

        for i in 0..50u64 {
            legacy.push(make_record(
                &format!("legacy-{i}"),
                "ws:a",
                now - 2 * OPEN_SESSION_MAX_AGE_MS - i * 1_000,
            ));
        }
        atomic_write_json(&path, &legacy).unwrap();

        let loaded = WorkspaceSessionsStore::load_from(path.clone());
        let zero = loaded.get("zero-ts").unwrap();
        assert_eq!(zero.last_active_at_ms, zero.created_at_ms);

        let history_count = loaded
            .sessions
            .iter()
            .filter(|s| s.id.starts_with("legacy-"))
            .count();
        assert_eq!(history_count, HISTORY_MAX_COUNT);
        assert!(loaded.get("legacy-0").is_some());
        assert!(loaded.get("legacy-29").is_some());
        assert!(loaded.get("legacy-30").is_none());

        // Persisted back to disk because backfill & prune ran
        let raw = fs::read_to_string(&path).unwrap();
        let on_disk: Vec<WorkspaceSessionRecord> = serde_json::from_str(&raw).unwrap();
        assert_eq!(on_disk.len(), 1 + HISTORY_MAX_COUNT);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn helpers_persist_stale_and_relative_age() {
        assert!(!should_persist_closed_tab(None, false, None));
        assert!(!should_persist_closed_tab(None, false, Some("   ")));
        assert!(should_persist_closed_tab(
            Some(AgentProfile::Claude),
            false,
            None
        ));
        assert!(should_persist_closed_tab(None, true, None));
        assert!(should_persist_closed_tab(None, false, Some("notes")));

        let now = 10 * OPEN_SESSION_MAX_AGE_MS;
        let stale_ts = now - OPEN_SESSION_MAX_AGE_MS;
        assert!(is_live_tab_stale(stale_ts, now, false, false, 2));
        assert!(!is_live_tab_stale(stale_ts + 1, now, false, false, 2));
        assert!(!is_live_tab_stale(stale_ts, now, true, false, 2));
        assert!(!is_live_tab_stale(stale_ts, now, false, true, 2));
        assert!(!is_live_tab_stale(stale_ts, now, false, false, 1));

        assert_eq!(format_relative_age(now - 59_999, now), "<1m");
        assert_eq!(format_relative_age(now - 60_000, now), "1m");
        assert_eq!(format_relative_age(now - 3_599_999, now), "59m");
        assert_eq!(format_relative_age(now - 3_600_000, now), "1h");
        assert_eq!(format_relative_age(now - 86_399_999, now), "23h");
        assert_eq!(format_relative_age(now - 86_400_000, now), "1d");
        assert_eq!(format_relative_age(now - 5 * 86_400_000, now), "5d");
    }

    #[test]
    fn upsert_preserves_existing_last_active_when_incoming_is_zero() {
        let mut store = WorkspaceSessionsStore::in_memory();
        let mut initial = make_record("s1", "ws:a", 50_000);
        initial.created_at_ms = 1_000;
        store.upsert(initial);

        let mut update = make_record("s1", "ws:a", 0);
        update.created_at_ms = 2_000;
        update.title = "Updated".to_string();
        store.upsert(update);

        let saved = store.get("s1").unwrap();
        assert_eq!(saved.last_active_at_ms, 50_000);
        assert_eq!(saved.title, "Updated");
    }

    #[test]
    fn upsert_does_not_evict_stale_records() {
        let now = now_ms();
        let mut store = WorkspaceSessionsStore::in_memory();
        let stale = make_record("stale", "ws:a", now - HISTORY_MAX_AGE_MS - 60_000);
        store.sessions.push(stale);

        store.upsert(make_record("fresh", "ws:a", now));

        assert!(store.get("stale").is_some());
        assert!(store.get("fresh").is_some());
    }

    #[test]
    fn toggle_pin_removes_pure_shell_and_keeps_agent_or_renamed() {
        let path = temp_store_path("toggle-pin-cleanup");
        let now = now_ms();
        let mut store = WorkspaceSessionsStore::load_from(path.clone());

        let mut shell = make_record("shell", "ws:a", now);
        shell.agent_profile = None;
        shell.pinned = true;
        store.upsert(shell);

        let mut renamed_shell = make_record("renamed-shell", "ws:a", now);
        renamed_shell.agent_profile = None;
        renamed_shell.custom_title = Some("Build logs".to_string());
        renamed_shell.pinned = true;
        store.upsert(renamed_shell);

        let mut agent = make_record("agent", "ws:a", now);
        agent.agent_profile = Some(AgentProfile::Claude);
        agent.pinned = true;
        store.upsert(agent);

        assert_eq!(store.toggle_pin("shell"), Some(false));
        assert!(store.get("shell").is_none());

        assert_eq!(store.toggle_pin("renamed-shell"), Some(false));
        assert!(!store.get("renamed-shell").unwrap().pinned);

        assert_eq!(store.toggle_pin("agent"), Some(false));
        assert!(!store.get("agent").unwrap().pinned);

        let reloaded = WorkspaceSessionsStore::load_from(path.clone());
        assert!(reloaded.get("shell").is_none());
        assert!(reloaded.get("renamed-shell").is_some());
        assert!(reloaded.get("agent").is_some());

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn all_pinned_subtopics_deduplicates_case_insensitively() {
        let now = now_ms();
        let mut store = WorkspaceSessionsStore::in_memory();

        let mut p1 = make_record("p1", "ws:a", now);
        p1.pinned = true;
        p1.subtopic = Some("Alpha".to_string());
        store.sessions.push(p1);

        let mut p2 = make_record("p2", "ws:b", now - 1_000);
        p2.pinned = true;
        p2.subtopic = Some("alpha".to_string());
        store.sessions.push(p2);

        let mut p3 = make_record("p3", "ws:b", now - 2_000);
        p3.pinned = true;
        p3.subtopic = Some("Beta".to_string());
        store.sessions.push(p3);

        let topics = store.all_pinned_subtopics();
        assert_eq!(topics.len(), 2);
        assert_eq!(topics, vec!["Alpha".to_string(), "Beta".to_string()]);
    }
}
