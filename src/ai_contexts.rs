//! Discovery of AI agent contexts, skills and CLI launch commands.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::config::{atomic_write_json, config_dir, home_dir};
use crate::palette::CustomColor;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentProfile {
    #[default]
    Agy,
    Claude,
    Copilot,
    OpenCode,
}

impl AgentProfile {
    pub const PRIMARY_SKILL_AGENTS: [Self; 4] =
        [Self::Agy, Self::Claude, Self::Copilot, Self::OpenCode];

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "agy" => Some(Self::Agy),
            "claude" => Some(Self::Claude),
            "copilot" => Some(Self::Copilot),
            "opencode" => Some(Self::OpenCode),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Claude => "claude",
            Self::Copilot => "copilot",
            Self::OpenCode => "opencode",
        }
    }

    pub fn label(self) -> &'static str {
        self.id()
    }

    pub fn cycle_skill_agent(self) -> Self {
        match self {
            Self::Agy => Self::Claude,
            Self::Claude => Self::Copilot,
            Self::Copilot => Self::OpenCode,
            Self::OpenCode => Self::Agy,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RootKind {
    #[default]
    Scan,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddRootOutcome {
    Added,
    ReEnabled,
    AlreadyPresent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarRowSpec {
    Group {
        id: String,
        name: String,
        collapsed: bool,
        count: usize,
    },
    Context {
        id: String,
        grouped: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextRoot {
    pub path: String,
    #[serde(default)]
    pub hub_mode: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub kind: RootKind,
}

fn default_true() -> bool {
    true
}

fn default_skills_height() -> f32 {
    195.0
}

fn default_sessions_height() -> f32 {
    260.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextConfig {
    pub roots: Vec<ContextRoot>,
    pub show_non_hub_folders: bool,
    pub selected_agent_profile: AgentProfile,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    #[serde(default = "default_sessions_height")]
    pub sessions_height: f32,
    #[serde(default = "default_skills_height")]
    pub skills_height: f32,
    #[serde(default)]
    pub context_colors: BTreeMap<String, String>,
    #[serde(default)]
    pub context_order: Vec<String>,
    #[serde(default)]
    pub context_aliases: BTreeMap<String, String>,
    #[serde(default)]
    pub context_groups: Vec<ContextGroup>,
    #[serde(default)]
    pub context_group_of: BTreeMap<String, String>,
    pub hidden_contexts: BTreeSet<String>,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self::with_roots(default_roots(&home_dir()))
    }
}

pub fn default_roots(home: &Path) -> Vec<ContextRoot> {
    let mut roots = Vec::new();
    let workspace = home.join("Projects").join("Workspace");
    if workspace.is_dir() {
        roots.push(ContextRoot {
            path: workspace.to_string_lossy().into_owned(),
            hub_mode: detect_hub_mode(&workspace),
            enabled: true,
            kind: RootKind::Scan,
        });
    }
    let personal = home.join("Projects").join("Personal");
    if personal.is_dir() {
        roots.push(ContextRoot {
            path: personal.to_string_lossy().into_owned(),
            hub_mode: false,
            enabled: roots.is_empty(),
            kind: RootKind::Scan,
        });
    }
    if roots.is_empty() {
        let projects = home.join("Projects");
        if projects.is_dir() {
            roots.push(ContextRoot {
                path: projects.to_string_lossy().into_owned(),
                hub_mode: detect_hub_mode(&projects),
                enabled: true,
                kind: RootKind::Scan,
            });
        }
    }
    roots
}

impl ContextConfig {
    fn with_roots(roots: Vec<ContextRoot>) -> Self {
        Self {
            roots,
            show_non_hub_folders: false,
            selected_agent_profile: AgentProfile::Agy,
            sidebar_open: true,
            sidebar_width: 280.0,
            sessions_height: default_sessions_height(),
            skills_height: default_skills_height(),
            context_colors: BTreeMap::new(),
            context_order: Vec::new(),
            context_aliases: BTreeMap::new(),
            context_groups: Vec::new(),
            context_group_of: BTreeMap::new(),
            hidden_contexts: BTreeSet::new(),
        }
    }

    #[cfg(not(test))]
    pub fn load() -> Self {
        Self::load_from(&config_dir().join("ai_contexts.json"), &home_dir())
    }

    #[cfg(test)]
    pub fn load() -> Self {
        // Keep test runs hermetic without reading host $HOME or user config.
        let _ = config_dir();
        Self::with_roots(Vec::new())
    }

    pub fn load_from(path: &Path, home: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::with_roots(default_roots(home));
        };
        let mut cfg: Self =
            serde_json::from_str(&raw).unwrap_or_else(|_| Self::with_roots(default_roots(home)));
        if cfg.roots.is_empty() {
            cfg.roots = default_roots(home);
        }
        cfg.clamp();
        cfg
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        atomic_write_json(path, self)
    }

    #[cfg(not(test))]
    pub fn save(&self) {
        let _ = self.save_to(&config_dir().join("ai_contexts.json"));
    }

    #[cfg(test)]
    pub fn save(&self) {}

    pub fn clamp(&mut self) {
        self.sidebar_width = self.sidebar_width.clamp(200.0, 520.0);
        self.sessions_height = self.sessions_height.clamp(120.0, 560.0);
        self.skills_height = self.skills_height.clamp(110.0, 460.0);
    }

    pub fn add_root_path(&mut self, path: &Path, kind: RootKind) -> AddRootOutcome {
        let canonical = canonical_or_same(path);
        let hub_mode = kind == RootKind::Scan && detect_hub_mode(&canonical);
        if let Some(existing) = self
            .roots
            .iter_mut()
            .find(|r| canonical_or_same(Path::new(&r.path)) == canonical)
        {
            if existing.enabled {
                return AddRootOutcome::AlreadyPresent;
            }
            existing.enabled = true;
            existing.kind = kind;
            existing.hub_mode = kind == RootKind::Scan && (existing.hub_mode || hub_mode);
            return AddRootOutcome::ReEnabled;
        }
        self.roots.push(ContextRoot {
            path: canonical.to_string_lossy().into_owned(),
            hub_mode,
            enabled: true,
            kind,
        });
        AddRootOutcome::Added
    }

    pub fn remove_root(&mut self, index: usize) {
        if index >= self.roots.len() {
            return;
        }
        let removed = self.roots.remove(index);
        if removed.kind == RootKind::Folder {
            let id = folder_context_id(Path::new(&removed.path));
            self.context_aliases.remove(&id);
            self.context_group_of.remove(&id);
            self.context_colors.remove(&id);
            self.context_order.retain(|other| other != &id);
            self.hidden_contexts.remove(&id);
        }
    }

    pub fn effective_group(&self, context_id: &str) -> Option<&str> {
        self.context_group_of
            .get(context_id)
            .filter(|gid| self.context_groups.iter().any(|g| &g.id == *gid))
            .map(String::as_str)
    }

    pub fn sibling_ids(&self, ordered_ids: &[String], context_id: &str) -> Vec<String> {
        let group = self.effective_group(context_id);
        ordered_ids
            .iter()
            .filter(|id| !self.is_hidden(id) && self.effective_group(id) == group)
            .cloned()
            .collect()
    }

    pub fn is_hidden(&self, context_id: &str) -> bool {
        self.hidden_contexts.contains(context_id)
    }

    pub fn set_context_hidden(&mut self, context_id: &str, hidden: bool) {
        if hidden {
            self.hidden_contexts.insert(context_id.to_string());
        } else {
            self.hidden_contexts.remove(context_id);
        }
    }

    pub fn drop_context(
        &mut self,
        current_ids: &[String],
        dragged: &str,
        target: DropTarget,
    ) -> bool {
        let Some(from) = current_ids.iter().position(|id| id == dragged) else {
            return false;
        };
        let mut order = current_ids.to_vec();
        order.remove(from);
        let (group, at) = match target {
            DropTarget::Context(target) => {
                let Some(to) = current_ids.iter().position(|id| id == target) else {
                    return false;
                };
                if from == to {
                    return false;
                }
                let group = self.effective_group(target).map(str::to_string);
                let same_segment = self.effective_group(dragged) == group.as_deref();
                let after = drop_lands_after(from, to, same_segment);
                let at = order.iter().position(|id| id == target).unwrap_or(0);
                (group, at + usize::from(after))
            }
            DropTarget::Group(gid) => {
                if !self.context_groups.iter().any(|g| g.id == gid) {
                    return false;
                }
                let at = order
                    .iter()
                    .rposition(|id| self.effective_group(id) == Some(gid))
                    .map_or(order.len(), |last| last + 1);
                (Some(gid.to_string()), at)
            }
        };
        order.insert(at, dragged.to_string());
        self.assign_context_group(dragged, group.as_deref());
        self.context_order = order;
        true
    }

    pub fn reorder_group(&mut self, group_id: &str, op: ContextOrderOp) {
        let current: Vec<String> = self.context_groups.iter().map(|g| g.id.clone()).collect();
        let next = reorder_context_ids(&current, group_id, op);
        self.context_groups
            .sort_by_key(|g| next.iter().position(|id| id == &g.id));
    }

    pub fn move_group_before(&mut self, dragged: &str, target: &str) {
        if dragged == target || !self.context_groups.iter().any(|g| g.id == target) {
            return;
        }
        let Some(from) = self.context_groups.iter().position(|g| g.id == dragged) else {
            return;
        };
        let group = self.context_groups.remove(from);
        let at = self
            .context_groups
            .iter()
            .position(|g| g.id == target)
            .unwrap_or(self.context_groups.len());
        self.context_groups.insert(at, group);
    }

    pub fn folder_root_index_for(&self, path: &Path) -> Option<usize> {
        let canonical = canonical_or_same(path);
        self.roots.iter().position(|r| {
            r.kind == RootKind::Folder && canonical_or_same(Path::new(&r.path)) == canonical
        })
    }

    pub fn set_context_alias(&mut self, id: &str, alias: Option<String>) {
        match alias.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
            Some(alias) => {
                self.context_aliases
                    .insert(id.to_string(), alias.to_string());
            }
            None => {
                self.context_aliases.remove(id);
            }
        }
    }

    pub fn create_group(&mut self, name: &str) -> String {
        let name = name.trim();
        let base = format!("g-{}", slugify(name));
        let mut id = base.clone();
        let mut suffix = 2usize;
        while self.context_groups.iter().any(|g| g.id == id) {
            id = format!("{base}-{suffix}");
            suffix += 1;
        }
        self.context_groups.push(ContextGroup {
            id: id.clone(),
            name: name.to_string(),
            collapsed: false,
        });
        id
    }

    pub fn rename_group(&mut self, id: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if let Some(group) = self.context_groups.iter_mut().find(|g| g.id == id) {
            group.name = name.to_string();
        }
    }

    pub fn delete_group(&mut self, id: &str) {
        self.context_groups.retain(|g| g.id != id);
        self.context_group_of.retain(|_, gid| gid != id);
    }

    pub fn assign_context_group(&mut self, context_id: &str, group_id: Option<&str>) {
        match group_id {
            Some(gid) if self.context_groups.iter().any(|g| g.id == gid) => {
                self.context_group_of
                    .insert(context_id.to_string(), gid.to_string());
            }
            Some(_) => {}
            None => {
                self.context_group_of.remove(context_id);
            }
        }
    }

    pub fn toggle_group_collapsed(&mut self, id: &str) {
        if let Some(group) = self.context_groups.iter_mut().find(|g| g.id == id) {
            group.collapsed = !group.collapsed;
        }
    }
}

fn canonical_or_same(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn scan_roots(roots: &[ContextRoot]) -> Vec<ContextRoot> {
    roots
        .iter()
        .filter(|r| r.kind == RootKind::Scan)
        .cloned()
        .collect()
}

pub enum DropTarget<'a> {
    Context(&'a str),
    Group(&'a str),
}

pub fn drop_lands_after(from: usize, target: usize, same_segment: bool) -> bool {
    same_segment && from < target
}

pub fn sidebar_rows(
    ordered_ids: &[String],
    config: &ContextConfig,
    searching: bool,
) -> Vec<SidebarRowSpec> {
    let visible: Vec<&String> = ordered_ids
        .iter()
        .filter(|id| !config.is_hidden(id))
        .collect();
    let group_of = |id: &String| {
        config
            .context_group_of
            .get(id)
            .filter(|gid| config.context_groups.iter().any(|g| &g.id == *gid))
    };
    let mut rows = Vec::new();
    for group in &config.context_groups {
        let members: Vec<&String> = visible
            .iter()
            .copied()
            .filter(|id| group_of(id) == Some(&group.id))
            .collect();
        if searching && members.is_empty() {
            continue;
        }
        let collapsed = group.collapsed && !searching;
        rows.push(SidebarRowSpec::Group {
            id: group.id.clone(),
            name: group.name.clone(),
            collapsed,
            count: members.len(),
        });
        if !collapsed {
            rows.extend(members.into_iter().map(|id| SidebarRowSpec::Context {
                id: id.clone(),
                grouped: true,
            }));
        }
    }
    rows.extend(
        visible
            .into_iter()
            .filter(|id| group_of(id).is_none())
            .map(|id| SidebarRowSpec::Context {
                id: id.clone(),
                grouped: false,
            }),
    );
    rows
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    if raw == "~" {
        return home_dir();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    PathBuf::from(raw)
}

pub fn detect_hub_mode(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let Ok(ft) = entry.file_type() else {
            return false;
        };
        if !ft.is_dir() {
            return false;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        !is_excluded_dir_name(&name) && name.ends_with("-Hub")
    })
}

pub fn is_excluded_dir_name(name: &str) -> bool {
    name.starts_with('.')
        || name.starts_with('_')
        || matches!(name, "Deprecated" | "node_modules" | "target")
}

pub fn resolve_effective_roots(
    config: &ContextConfig,
    cli_roots: &[PathBuf],
) -> (Vec<ContextRoot>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut roots: Vec<ContextRoot> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();

    for cli_root in cli_roots {
        if !cli_root.is_dir() {
            warnings.push(format!(
                "contexts-root not found or unreadable: {}",
                cli_root.display()
            ));
            continue;
        }
        let canonical = fs::canonicalize(cli_root).unwrap_or_else(|_| cli_root.clone());
        if seen.insert(canonical) {
            roots.push(ContextRoot {
                path: cli_root.to_string_lossy().into_owned(),
                hub_mode: detect_hub_mode(cli_root),
                enabled: true,
                kind: RootKind::Scan,
            });
        }
    }

    for root in &config.roots {
        if !root.enabled {
            continue;
        }
        let path = PathBuf::from(&root.path);
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        if seen.insert(canonical) {
            roots.push(root.clone());
        }
    }

    (roots, warnings)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextFilePresence {
    pub agents_md: bool,
    pub claude_md: bool,
    pub context_md: bool,
}

impl ContextFilePresence {
    pub fn any(&self) -> bool {
        self.agents_md || self.claude_md || self.context_md
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubRepository {
    pub name: String,
    pub group: Option<String>,
    pub path: PathBuf,
    pub git_branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredContext {
    pub id: String,
    pub name: String,
    pub root_name: String,
    pub root_path: PathBuf,
    pub path: PathBuf,
    pub is_hub: bool,
    pub is_folder: bool,
    pub color: CustomColor,
    pub git_branch: Option<String>,
    pub context_files: ContextFilePresence,
    pub sub_repos: Vec<SubRepository>,
}

#[derive(Debug, Clone, Default)]
pub struct ContextCatalog {
    pub contexts: Vec<DiscoveredContext>,
}

pub fn context_id_for(root_name: &str, context_name: &str) -> String {
    format!("{}:{}", slugify(root_name), slugify(context_name))
}

pub fn folder_context_id(path: &Path) -> String {
    let canonical = canonical_or_same(path);
    let name = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("root");
    let hash = canonical
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        });
    format!("folder:{}-{:08x}", slugify(name), hash as u32)
}

fn unique_context_id(root_name: &str, name: &str, used: &mut HashSet<String>) -> String {
    let base = context_id_for(root_name, name);
    let mut id = base.clone();
    let mut suffix = 2usize;
    while !used.insert(id.clone()) {
        id = format!("{base}-{suffix}");
        suffix += 1;
    }
    id
}

fn slugify(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "context".to_string()
    } else {
        out
    }
}

pub fn deterministic_color(name: &str) -> CustomColor {
    let mut hash: usize = 5381;
    for b in name.as_bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(*b as usize);
    }
    CustomColor::ALL[hash % CustomColor::ALL.len()]
}

fn read_git_branch(dir: &Path) -> Option<String> {
    let git_entry = dir.join(".git");
    let head_path = if git_entry.is_dir() {
        git_entry.join("HEAD")
    } else if git_entry.is_file() {
        // Support git worktrees/submodules with `gitdir: ...`
        let raw = fs::read_to_string(&git_entry).ok()?;
        let rel = raw.strip_prefix("gitdir:")?.trim();
        let target = PathBuf::from(rel);
        let resolved = if target.is_absolute() {
            target
        } else {
            dir.join(target)
        };
        resolved.join("HEAD")
    } else {
        return None;
    };
    let head = fs::read_to_string(head_path).ok()?;
    let trimmed = head.trim();
    if let Some(branch) = trimmed.strip_prefix("ref: refs/heads/") {
        Some(branch.to_string())
    } else if let Some(other) = trimmed.strip_prefix("ref: ") {
        Some(other.to_string())
    } else if trimmed.len() >= 7 {
        Some(trimmed[..7].to_string())
    } else {
        None
    }
}

fn detect_context_files(dir: &Path) -> ContextFilePresence {
    ContextFilePresence {
        agents_md: dir.join("AGENTS.md").is_file(),
        claude_md: dir.join("CLAUDE.md").is_file(),
        context_md: dir.join("CONTEXT.md").is_file(),
    }
}

fn sorted_child_dirs(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_excluded_dir_name(&name) {
            continue;
        }
        items.push((name, entry.path()));
    }
    items.sort_by_key(|a| a.0.to_ascii_lowercase());
    items
}

fn discover_sub_repos(context_dir: &Path) -> Vec<SubRepository> {
    let mut repos = Vec::new();

    let harness = context_dir.join("harness");
    if harness.is_dir() {
        repos.push(SubRepository {
            name: "harness".to_string(),
            group: None,
            git_branch: read_git_branch(&harness),
            path: harness,
        });
    }

    let repos_dir = context_dir.join("repos");
    if repos_dir.is_dir() {
        for (name, path) in sorted_child_dirs(&repos_dir) {
            let has_git = path.join(".git").exists();
            if has_git {
                repos.push(SubRepository {
                    name,
                    group: None,
                    git_branch: read_git_branch(&path),
                    path,
                });
                continue;
            }
            let nested = sorted_child_dirs(&path);
            if nested.is_empty() {
                repos.push(SubRepository {
                    name,
                    group: None,
                    git_branch: None,
                    path,
                });
            } else {
                for (child_name, child_path) in nested {
                    repos.push(SubRepository {
                        name: child_name,
                        group: Some(name.clone()),
                        git_branch: read_git_branch(&child_path),
                        path: child_path,
                    });
                }
            }
        }
    }

    repos
}

pub fn discover_catalog(roots: &[ContextRoot], show_non_hub_folders: bool) -> ContextCatalog {
    let mut contexts = Vec::new();
    let mut used_ids: HashSet<String> = HashSet::new();

    for root in roots {
        if !root.enabled {
            continue;
        }
        let root_path = PathBuf::from(&root.path);
        if !root_path.is_dir() {
            continue;
        }
        let root_name = root_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("root")
            .to_string();

        if root.kind == RootKind::Folder {
            let id = folder_context_id(&root_path);
            used_ids.insert(id.clone());
            contexts.push(DiscoveredContext {
                id,
                color: deterministic_color(&root_name),
                git_branch: read_git_branch(&root_path),
                name: root_name.clone(),
                root_name,
                context_files: detect_context_files(&root_path),
                path: root_path.clone(),
                root_path,
                is_hub: false,
                is_folder: true,
                sub_repos: Vec::new(),
            });
            continue;
        }

        if root.hub_mode {
            let root_files = detect_context_files(&root_path);
            if root_files.any() {
                let root_ctx_id = context_id_for(&root_name, "root");
                if used_ids.insert(root_ctx_id.clone()) {
                    contexts.push(DiscoveredContext {
                        id: root_ctx_id,
                        color: deterministic_color(&root_name),
                        git_branch: read_git_branch(&root_path),
                        name: root_name.clone(),
                        root_name: root_name.clone(),
                        root_path: root_path.clone(),
                        path: root_path.clone(),
                        is_hub: true,
                        is_folder: false,
                        context_files: root_files,
                        sub_repos: Vec::new(),
                    });
                }
            }
        }

        for (name, path) in sorted_child_dirs(&root_path) {
            let context_files = detect_context_files(&path);
            let is_hub_named = name.ends_with("-Hub");
            let has_direct_context = context_files.any();
            let is_hub = is_hub_named || (root.hub_mode && has_direct_context);

            if root.hub_mode && !show_non_hub_folders && !is_hub {
                continue;
            }

            let id = unique_context_id(&root_name, &name, &mut used_ids);

            let sub_repos = discover_sub_repos(&path);
            contexts.push(DiscoveredContext {
                id,
                color: deterministic_color(&name),
                git_branch: read_git_branch(&path),
                name,
                root_name: root_name.clone(),
                root_path: root_path.clone(),
                path,
                is_hub,
                is_folder: false,
                context_files,
                sub_repos,
            });
        }
    }

    let scanned: HashSet<PathBuf> = contexts
        .iter()
        .filter(|c| !c.is_folder)
        .map(|c| canonical_or_same(&c.path))
        .collect();
    contexts.retain(|c| !c.is_folder || !scanned.contains(&canonical_or_same(&c.path)));

    ContextCatalog { contexts }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextOrderOp {
    Up,
    Down,
    ToTop,
    ToBottom,
}

pub fn apply_context_preferences(catalog: &mut ContextCatalog, config: &ContextConfig) {
    for ctx in &mut catalog.contexts {
        let base_name = ctx
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .map_or_else(|| ctx.name.clone(), str::to_string);
        ctx.color = config
            .context_colors
            .get(&ctx.id)
            .and_then(|name| CustomColor::from_name(name))
            .unwrap_or_else(|| deterministic_color(&base_name));
        ctx.name = config
            .context_aliases
            .get(&ctx.id)
            .cloned()
            .unwrap_or(base_name);
    }

    if !config.context_order.is_empty() {
        let rank: BTreeMap<&str, usize> = config
            .context_order
            .iter()
            .enumerate()
            .map(|(idx, id)| (id.as_str(), idx))
            .collect();
        catalog
            .contexts
            .sort_by_key(|ctx| rank.get(ctx.id.as_str()).copied().unwrap_or(usize::MAX));
    }
}

pub fn reorder_context_ids(
    current_ids: &[String],
    target_id: &str,
    op: ContextOrderOp,
) -> Vec<String> {
    let mut order: Vec<String> = Vec::with_capacity(current_ids.len());
    let mut seen: HashSet<String> = HashSet::new();
    for id in current_ids {
        if seen.insert(id.clone()) {
            order.push(id.clone());
        }
    }
    let Some(pos) = order.iter().position(|id| id == target_id) else {
        return order;
    };
    match op {
        ContextOrderOp::Up => {
            if pos > 0 {
                order.swap(pos, pos - 1);
            }
        }
        ContextOrderOp::Down => {
            if pos + 1 < order.len() {
                order.swap(pos, pos + 1);
            }
        }
        ContextOrderOp::ToTop => {
            if pos > 0 {
                let item = order.remove(pos);
                order.insert(0, item);
            }
        }
        ContextOrderOp::ToBottom => {
            let item = order.remove(pos);
            order.push(item);
        }
    }
    order
}

pub fn reorder_among_siblings(
    current_ids: &[String],
    siblings: &[String],
    target_id: &str,
    op: ContextOrderOp,
) -> Vec<String> {
    let mut reordered = reorder_context_ids(siblings, target_id, op).into_iter();
    current_ids
        .iter()
        .map(|id| match siblings.contains(id) {
            true => reordered.next().unwrap_or_else(|| id.clone()),
            false => id.clone(),
        })
        .collect()
}

pub fn resolve_cli_context<'a>(
    catalog: &'a ContextCatalog,
    query: &str,
) -> Option<&'a DiscoveredContext> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let q_lower = q.to_ascii_lowercase();
    catalog
        .contexts
        .iter()
        .find(|c| c.id.eq_ignore_ascii_case(q))
        .or_else(|| {
            catalog
                .contexts
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(q))
        })
        .or_else(|| {
            let q_path = Path::new(q);
            catalog.contexts.iter().find(|c| c.path == q_path)
        })
        .or_else(|| {
            catalog
                .contexts
                .iter()
                .find(|c| c.name.to_ascii_lowercase().contains(&q_lower))
        })
}

pub fn filter_contexts<'a>(
    contexts: &'a [DiscoveredContext],
    query: &str,
) -> Vec<&'a DiscoveredContext> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return contexts.iter().collect();
    }
    contexts
        .iter()
        .filter(|c| {
            c.name.to_ascii_lowercase().contains(&q)
                || c.root_name.to_ascii_lowercase().contains(&q)
                || c.sub_repos
                    .iter()
                    .any(|r| r.name.to_ascii_lowercase().contains(&q))
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkillScope {
    Hub,
    SharedHub,
    Global,
}

impl SkillScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Hub => "Hub",
            Self::SharedHub => "Shared",
            Self::Global => "Global",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSkill {
    pub name: String,
    pub description: String,
    pub scope: SkillScope,
    pub skill_md_path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerMode {
    NoGatilho,
    Immediate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    pub context_id: String,
    pub cwd: PathBuf,
    pub title: String,
    pub color: CustomColor,
    pub command: String,
    pub submit: bool,
    pub draft: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AvailableAgents {
    pub agy: bool,
    pub claude: bool,
    pub copilot: bool,
    pub opencode: bool,
}

impl AvailableAgents {
    pub fn is_available(&self, agent: AgentProfile) -> bool {
        match agent {
            AgentProfile::Agy => self.agy,
            AgentProfile::Claude => self.claude,
            AgentProfile::Copilot => self.copilot,
            AgentProfile::OpenCode => self.opencode,
        }
    }
}

pub fn default_global_skill_roots(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".agents/skills"),
        home.join(".claude/skills"),
        home.join(".config/opencode/skills"),
    ]
}

pub fn parse_skill_frontmatter(raw: &str, fallback_name: &str) -> (String, String) {
    let mut lines = raw.lines();
    let first = lines.next().map(str::trim).unwrap_or("");
    if first != "---" {
        return (fallback_name.to_string(), String::new());
    }

    let mut name: Option<String> = None;
    let mut desc_lines: Vec<String> = Vec::new();
    let mut in_description_block = false;

    for line in lines {
        let trimmed = line.trim();
        if trimmed == "---" {
            break;
        }
        if in_description_block {
            if line.starts_with(' ') || line.starts_with('\t') {
                if !trimmed.is_empty() {
                    desc_lines.push(trimmed.to_string());
                }
                continue;
            }
            in_description_block = false;
        }

        if let Some(rest) = trimmed.strip_prefix("name:") {
            let v = unquote_yaml(rest.trim());
            if !v.is_empty() {
                name = Some(v);
            }
        } else if let Some(rest) = trimmed.strip_prefix("description:") {
            let val = rest.trim();
            if val == ">" || val == ">-" || val == "|" || val == "|-" {
                in_description_block = true;
            } else {
                let v = unquote_yaml(val);
                if !v.is_empty() {
                    desc_lines.push(v);
                }
            }
        }
    }

    (
        name.unwrap_or_else(|| fallback_name.to_string()),
        desc_lines.join(" "),
    )
}

fn unquote_yaml(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        s[1..s.len() - 1].trim().to_string()
    } else {
        s.to_string()
    }
}

fn collect_skills_in_dir(
    skills_dir: &Path,
    scope: SkillScope,
    seen: &mut BTreeMap<String, DiscoveredSkill>,
) {
    for (folder_name, skill_dir) in sorted_child_dirs(skills_dir) {
        let skill_md = skill_dir.join("SKILL.md");
        if !skill_md.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&skill_md) else {
            continue;
        };
        let (name, description) = parse_skill_frontmatter(&raw, &folder_name);
        let key = name.to_ascii_lowercase();
        seen.entry(key).or_insert(DiscoveredSkill {
            name,
            description,
            scope,
            skill_md_path: skill_md,
        });
    }
}

pub fn discover_skills_for_context(
    context: Option<&DiscoveredContext>,
    roots: &[ContextRoot],
    global_skill_roots: &[PathBuf],
) -> Vec<DiscoveredSkill> {
    let mut seen: BTreeMap<String, DiscoveredSkill> = BTreeMap::new();

    if let Some(ctx) = context {
        for rel in [
            ".agents/skills",
            ".claude/skills",
            ".opencode/skills",
            "skills",
            "harness/.claude/skills",
        ] {
            collect_skills_in_dir(&ctx.path.join(rel), SkillScope::Hub, &mut seen);
        }
    }

    for root in roots {
        if !root.enabled || root.kind == RootKind::Folder {
            continue;
        }
        let root_path = Path::new(&root.path);
        for rel in ["Shared-Hub/skills", ".agents/skills", ".claude/skills"] {
            collect_skills_in_dir(&root_path.join(rel), SkillScope::SharedHub, &mut seen);
        }
        let shared_skills_dir = root_path.join("Shared-Hub/skills");
        if let Ok(entries) = fs::read_dir(&shared_skills_dir) {
            let mut nested_dirs: Vec<PathBuf> = entries
                .filter_map(|e| e.ok())
                .map(|e| e.path().join("skills"))
                .filter(|p| p.is_dir())
                .collect();
            nested_dirs.sort();
            for nested in nested_dirs {
                collect_skills_in_dir(&nested, SkillScope::SharedHub, &mut seen);
            }
        }
    }

    for global_dir in global_skill_roots {
        collect_skills_in_dir(global_dir, SkillScope::Global, &mut seen);
    }

    let mut out: Vec<DiscoveredSkill> = seen.into_values().collect();
    out.sort_by(|a, b| {
        a.scope.cmp(&b.scope).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    out
}

pub fn filter_skills<'a>(skills: &'a [DiscoveredSkill], query: &str) -> Vec<&'a DiscoveredSkill> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return skills.iter().collect();
    }
    skills
        .iter()
        .filter(|s| {
            s.name.to_ascii_lowercase().contains(&q)
                || s.description.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

fn double_quote_arg(raw: &str) -> String {
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace('`', "\\`");
    format!("\"{escaped}\"")
}

pub fn build_launch_spec(
    context: &DiscoveredContext,
    target_cwd: Option<&Path>,
    skill: &DiscoveredSkill,
    agent: AgentProfile,
    mode: TriggerMode,
) -> LaunchSpec {
    let cwd = target_cwd
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| context.path.clone());

    let prompt = match mode {
        TriggerMode::NoGatilho => format!(
            "Use the skill {} ({}): ",
            skill.name,
            skill.skill_md_path.display()
        ),
        TriggerMode::Immediate => format!(
            "Use the skill {} ({})",
            skill.name,
            skill.skill_md_path.display()
        ),
    };
    let quoted_prompt = double_quote_arg(&prompt);

    let (command, draft) = match mode {
        TriggerMode::NoGatilho => (build_agent_bare_command(agent), Some(prompt)),
        TriggerMode::Immediate => {
            let cmd = match agent {
                AgentProfile::Agy => format!("agy -i {quoted_prompt}"),
                AgentProfile::Claude => format!("claude {quoted_prompt}"),
                AgentProfile::Copilot => format!("copilot -i {quoted_prompt}"),
                AgentProfile::OpenCode => format!("opencode --standalone --prompt {quoted_prompt}"),
            };
            (cmd, None)
        }
    };

    LaunchSpec {
        context_id: context.id.clone(),
        cwd,
        title: format!("{}: {}", context.name, skill.name),
        color: context.color,
        command,
        submit: true,
        draft,
    }
}

pub fn resolve_skill_target_context(
    active_context: Option<&DiscoveredContext>,
    skill: &DiscoveredSkill,
    catalog: &ContextCatalog,
    roots: &[ContextRoot],
    fallback_cwd: PathBuf,
) -> DiscoveredContext {
    if let Some(ctx) = active_context {
        return ctx.clone();
    }

    // Prefer the most specific Hub/Context owning the skill file (longer path wins over root)
    if let Some(owner) = catalog
        .contexts
        .iter()
        .filter(|c| skill.skill_md_path.starts_with(&c.path))
        .max_by_key(|c| c.path.as_os_str().len())
    {
        return owner.clone();
    }

    // Fall back to the root context (e.g. Workspace) or the first enabled ContextRoot
    if let Some(root_ctx) = catalog
        .contexts
        .iter()
        .find(|c| !c.is_folder && c.path == c.root_path)
        .or_else(|| catalog.contexts.iter().find(|c| !c.is_folder))
    {
        return root_ctx.clone();
    }

    if let Some(root) = roots.iter().find(|r| r.enabled && r.kind == RootKind::Scan) {
        let root_path = PathBuf::from(&root.path);
        let root_name = root_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Workspace")
            .to_string();
        return DiscoveredContext {
            id: context_id_for(&root_name, "root"),
            color: deterministic_color(&root_name),
            git_branch: read_git_branch(&root_path),
            name: root_name.clone(),
            root_name,
            root_path: root_path.clone(),
            path: root_path,
            is_hub: root.hub_mode,
            is_folder: false,
            context_files: ContextFilePresence::default(),
            sub_repos: Vec::new(),
        };
    }

    DiscoveredContext {
        id: "workspace:home".to_string(),
        name: "Workspace".to_string(),
        root_name: "Home".to_string(),
        root_path: fallback_cwd.clone(),
        path: fallback_cwd,
        is_hub: false,
        is_folder: false,
        color: CustomColor::Blue,
        git_branch: None,
        context_files: ContextFilePresence::default(),
        sub_repos: Vec::new(),
    }
}

pub fn build_agent_bare_command(agent: AgentProfile) -> String {
    match agent {
        AgentProfile::Agy => "agy".to_string(),
        AgentProfile::Claude => "claude".to_string(),
        AgentProfile::Copilot => "copilot".to_string(),
        AgentProfile::OpenCode => "opencode --standalone".to_string(),
    }
}

fn command_exists(bin_name: &str, search_dirs: &[PathBuf]) -> bool {
    search_dirs.iter().any(|dir| {
        let candidate = dir.join(bin_name);
        if !candidate.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::metadata(&candidate)
                .map(|m| m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        }
        #[cfg(not(unix))]
        {
            true
        }
    })
}

pub fn detect_available_agents(home: &Path, path_env: Option<&str>) -> AvailableAgents {
    let mut dirs = vec![
        home.join(".local/bin"),
        home.join(".opencode/bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(raw_path) = path_env {
        dirs.extend(std::env::split_paths(raw_path));
    }
    AvailableAgents {
        agy: command_exists("agy", &dirs),
        claude: command_exists("claude", &dirs),
        copilot: command_exists("copilot", &dirs),
        opencode: command_exists("opencode", &dirs),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum ContextFileKind {
    AgentsMd,
    ClaudeMd,
    ContextMd,
}

impl ContextFileKind {
    pub fn filename(self) -> &'static str {
        match self {
            Self::AgentsMd => "AGENTS.md",
            Self::ClaudeMd => "CLAUDE.md",
            Self::ContextMd => "CONTEXT.md",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CreateContextRequest {
    pub root_path: PathBuf,
    pub name: String,
    pub init_git: bool,
    pub create_agents_md: bool,
    pub create_context_md: bool,
}

pub fn validate_context_name(root_path: &Path, name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.len() < 2 || trimmed.len() > 64 {
        return Err("Name must be between 2 and 64 characters.".to_string());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return Err("Name cannot contain path separators or '..'.".to_string());
    }
    if trimmed.starts_with('_') || trimmed.starts_with('.') {
        return Err("Name cannot start with '_' or '.'.".to_string());
    }
    let first = trimmed.chars().next().unwrap_or(' ');
    if !first.is_ascii_alphanumeric() {
        return Err("Name must start with an ASCII letter or digit.".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err("Use only letters, digits, '.', '_', or '-'.".to_string());
    }
    if matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "_keys" | "__to_review" | "deprecated" | "node_modules" | "target"
    ) {
        return Err(format!("'{trimmed}' is a reserved folder name."));
    }
    if let Ok(entries) = fs::read_dir(root_path) {
        for entry in entries.flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(trimmed)
            {
                return Err(format!("A folder named '{trimmed}' already exists."));
            }
        }
    }
    Ok(trimmed.to_string())
}

pub fn default_context_file_content(context_name: &str, kind: ContextFileKind) -> String {
    match kind {
        ContextFileKind::ClaudeMd => "@AGENTS.md\n".to_string(),
        ContextFileKind::AgentsMd => format!(
            "# {context_name}\n\n## Context\n- Read [CONTEXT.md](./CONTEXT.md) for canonical domain terms.\n\n## Rules\n- Document repository boundaries, conventions, and verification steps here.\n"
        ),
        ContextFileKind::ContextMd => format!(
            "# {context_name}\n\nDomain glossary for {context_name}.\n\n## Language\n\n**Term**:\nCanonical definition.\n_Avoid_: synonym\n"
        ),
    }
}

pub fn create_context(req: &CreateContextRequest) -> Result<PathBuf, String> {
    if !req.root_path.is_dir() {
        return Err(format!(
            "Parent root does not exist: {}",
            req.root_path.display()
        ));
    }
    let clean_name = validate_context_name(&req.root_path, &req.name)?;
    let target = req.root_path.join(&clean_name);
    fs::create_dir_all(&target).map_err(|e| format!("Failed to create folder: {e}"))?;

    if req.create_agents_md {
        let _ =
            scaffold_or_write_context_file(&target, &clean_name, ContextFileKind::AgentsMd, None)?;
    }
    if req.create_context_md {
        let _ =
            scaffold_or_write_context_file(&target, &clean_name, ContextFileKind::ContextMd, None)?;
    }
    if req.init_git {
        let status = Command::new("git")
            .arg("init")
            .arg("-q")
            .current_dir(&target)
            .status()
            .map_err(|e| format!("Failed to run git init: {e}"))?;
        if !status.success() {
            return Err("git init exited with non-zero status.".to_string());
        }
    }
    Ok(target)
}

pub fn read_context_file(context_path: &Path, kind: ContextFileKind) -> Result<String, String> {
    let file_path = context_path.join(kind.filename());
    fs::read_to_string(&file_path)
        .map_err(|e| format!("Failed to read {}: {e}", file_path.display()))
}

pub fn scaffold_or_write_context_file(
    context_path: &Path,
    context_name: &str,
    kind: ContextFileKind,
    override_content: Option<&str>,
) -> Result<(PathBuf, String), String> {
    let file_path = context_path.join(kind.filename());
    let content = match override_content {
        Some(text) => text.to_string(),
        None => {
            if file_path.is_file() {
                let existing = fs::read_to_string(&file_path)
                    .map_err(|e| format!("Failed to read {}: {e}", file_path.display()))?;
                return Ok((file_path, existing));
            }
            default_context_file_content(context_name, kind)
        }
    };
    let tmp = context_path.join(format!(".{}.tmp", kind.filename()));
    fs::write(&tmp, content.as_bytes())
        .map_err(|e| format!("Failed to write {}: {e}", file_path.display()))?;
    fs::rename(&tmp, &file_path)
        .map_err(|e| format!("Failed to save {}: {e}", file_path.display()))?;
    Ok((file_path, content))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "velocitty-ai-ctx-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn agent_profile_parses_and_cycles_primary_trio() {
        assert_eq!(AgentProfile::parse("AGY"), Some(AgentProfile::Agy));
        assert_eq!(AgentProfile::parse("claude"), Some(AgentProfile::Claude));
        assert_eq!(AgentProfile::parse("Copilot"), Some(AgentProfile::Copilot));
        assert_eq!(
            AgentProfile::parse("opencode"),
            Some(AgentProfile::OpenCode)
        );
        assert_eq!(AgentProfile::parse("unknown"), None);

        assert_eq!(AgentProfile::Agy.cycle_skill_agent(), AgentProfile::Claude);
        assert_eq!(
            AgentProfile::Claude.cycle_skill_agent(),
            AgentProfile::Copilot
        );
        assert_eq!(
            AgentProfile::Copilot.cycle_skill_agent(),
            AgentProfile::OpenCode
        );
        assert_eq!(
            AgentProfile::OpenCode.cycle_skill_agent(),
            AgentProfile::Agy
        );
    }

    #[test]
    fn context_config_defaults_and_roundtrip_without_touching_host_home() {
        let dir = temp_test_dir("config");
        let fake_home = dir.join("home");
        fs::create_dir_all(fake_home.join("Projects/Workspace/Cloud-Hub")).unwrap();
        fs::create_dir_all(fake_home.join("Projects/Personal")).unwrap();

        let cfg_path = dir.join("ai_contexts.json");
        let cfg = ContextConfig::load_from(&cfg_path, &fake_home);
        assert_eq!(cfg.roots.len(), 2);
        assert!(cfg.roots[0].path.ends_with("Projects/Workspace"));
        assert!(cfg.roots[0].hub_mode);
        assert!(cfg.roots[0].enabled);
        assert!(cfg.roots[1].path.ends_with("Projects/Personal"));
        assert!(!cfg.roots[1].hub_mode);
        assert!(!cfg.roots[1].enabled);

        let mut modified = cfg;
        assert_eq!(modified.sessions_height, 260.0);
        modified.selected_agent_profile = AgentProfile::Copilot;
        modified.sidebar_width = 640.0;
        modified.sessions_height = 50.0;
        modified.skills_height = 999.0;
        modified.clamp();
        assert_eq!(modified.sidebar_width, 520.0);
        assert_eq!(modified.sessions_height, 120.0);
        assert_eq!(modified.skills_height, 460.0);
        modified.sessions_height = 999.0;
        modified.clamp();
        assert_eq!(modified.sessions_height, 560.0);
        modified.save_to(&cfg_path).unwrap();

        let reloaded = ContextConfig::load_from(&cfg_path, &fake_home);
        assert_eq!(reloaded.selected_agent_profile, AgentProfile::Copilot);
        assert_eq!(reloaded.sidebar_width, 520.0);
        assert_eq!(reloaded.sessions_height, 560.0);
        assert_eq!(reloaded.skills_height, 460.0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_roots_auto_detect_hub_mode_and_warn_on_missing() {
        let dir = temp_test_dir("cli-roots");
        let hub_root = dir.join("my-hubs");
        let flat_root = dir.join("flat");
        let missing_root = dir.join("does-not-exist");
        fs::create_dir_all(hub_root.join("Alpha-Hub")).unwrap();
        fs::create_dir_all(flat_root.join("notes")).unwrap();

        let cfg = ContextConfig {
            roots: vec![],
            ..ContextConfig::default()
        };
        let (roots, warnings) = resolve_effective_roots(&cfg, &[hub_root, flat_root, missing_root]);
        assert_eq!(roots.len(), 2);
        assert!(roots[0].hub_mode);
        assert!(roots[0].enabled);
        assert!(!roots[1].hub_mode);
        assert_eq!(warnings.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn catalog_discovers_hubs_context_files_and_depth2_repos_with_exclusions() {
        let dir = temp_test_dir("catalog");
        let root = dir.join("Workspace");

        // Hubs & context-file dirs
        fs::create_dir_all(root.join("DevOps-Hub/repos/gitops/gitops-cluster/.git")).unwrap();
        fs::write(
            root.join("DevOps-Hub/repos/gitops/gitops-cluster/.git/HEAD"),
            "ref: refs/heads/main\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("DevOps-Hub/repos/Deprecated/old-repo")).unwrap();
        fs::create_dir_all(root.join("Platform-Hub/harness")).unwrap();
        fs::create_dir_all(root.join("Shared-Hub")).unwrap();
        fs::write(root.join("Shared-Hub/AGENTS.md"), "# Shared\n").unwrap();

        // Non--Hub directory with direct AGENTS.md should still be discovered in hub_mode
        fs::create_dir_all(root.join("SpecialProject")).unwrap();
        fs::write(root.join("SpecialProject/AGENTS.md"), "# Special\n").unwrap();

        // Excluded / unstructured folders
        fs::create_dir_all(root.join("_keys")).unwrap();
        fs::create_dir_all(root.join("__TO_REVIEW")).unwrap();
        fs::create_dir_all(root.join("Deprecated")).unwrap();
        fs::create_dir_all(root.join(".agents")).unwrap();
        fs::create_dir_all(root.join("Apps")).unwrap();

        let roots = vec![ContextRoot {
            path: root.to_string_lossy().into_owned(),
            hub_mode: true,
            enabled: true,
            kind: RootKind::Scan,
        }];

        let catalog = discover_catalog(&roots, false);
        let names: Vec<&str> = catalog.contexts.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["DevOps-Hub", "Platform-Hub", "Shared-Hub", "SpecialProject"]
        );

        let devops = resolve_cli_context(&catalog, "devops-hub").unwrap();
        assert_eq!(devops.id, "workspace:devops-hub");
        assert!(devops.is_hub);
        assert_eq!(devops.sub_repos.len(), 1);
        assert_eq!(devops.sub_repos[0].name, "gitops-cluster");
        assert_eq!(devops.sub_repos[0].group.as_deref(), Some("gitops"));
        assert_eq!(devops.sub_repos[0].git_branch.as_deref(), Some("main"));

        let platform = resolve_cli_context(&catalog, "workspace:platform-hub").unwrap();
        assert_eq!(platform.sub_repos.len(), 1);
        assert_eq!(platform.sub_repos[0].name, "harness");

        // Enabling show_non_hub_folders surfaces Apps while still excluding _keys/__TO_REVIEW/Deprecated/.agents
        let expanded = discover_catalog(&roots, true);
        let exp_names: Vec<&str> = expanded.contexts.iter().map(|c| c.name.as_str()).collect();
        assert!(exp_names.contains(&"Apps"));
        assert!(!exp_names.contains(&"_keys"));
        assert!(!exp_names.contains(&"__TO_REVIEW"));
        assert!(!exp_names.contains(&"Deprecated"));
        assert!(!exp_names.contains(&".agents"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skills_discover_with_scope_precedence_and_frontmatter_parsing() {
        let dir = temp_test_dir("skills");
        let root = dir.join("Workspace");
        let hub = root.join("Infra-Hub");
        let shared = root.join("Shared-Hub/skills");
        let global_agents = dir.join("fake-home/.agents/skills");
        let global_claude = dir.join("fake-home/.claude/skills");

        fs::create_dir_all(hub.join(".claude/skills/deploy")).unwrap();
        fs::write(
            hub.join(".claude/skills/deploy/SKILL.md"),
            "---\nname: deploy\ndescription: Hub deploy override\n---\n# Deploy\n",
        )
        .unwrap();

        fs::create_dir_all(shared.join("deploy")).unwrap();
        fs::write(
            shared.join("deploy/SKILL.md"),
            "---\nname: deploy\ndescription: Shared deploy should lose\n---\n",
        )
        .unwrap();

        fs::create_dir_all(shared.join("log-inspector")).unwrap();
        fs::write(
            shared.join("log-inspector/SKILL.md"),
            "---\nname: log-inspector\ndescription: >\n  Reads cluster logs\n  across workloads.\n---\n",
        )
        .unwrap();

        fs::create_dir_all(global_agents.join("tdd")).unwrap();
        fs::write(
            global_agents.join("tdd/SKILL.md"),
            "---\ndescription: Test driven workflow\n---\n",
        )
        .unwrap();
        fs::create_dir_all(&global_claude).unwrap();

        let roots = vec![ContextRoot {
            path: root.to_string_lossy().into_owned(),
            hub_mode: true,
            enabled: true,
            kind: RootKind::Scan,
        }];
        let catalog = discover_catalog(&roots, false);
        let infra = resolve_cli_context(&catalog, "Infra-Hub").unwrap();

        let skills =
            discover_skills_for_context(Some(infra), &roots, &[global_agents, global_claude]);
        assert_eq!(skills.len(), 3);

        let deploy = skills.iter().find(|s| s.name == "deploy").unwrap();
        assert_eq!(deploy.scope, SkillScope::Hub);
        assert_eq!(deploy.description, "Hub deploy override");

        let inspector = skills.iter().find(|s| s.name == "log-inspector").unwrap();
        assert_eq!(inspector.scope, SkillScope::SharedHub);
        assert!(inspector.description.contains("Reads cluster logs"));

        let tdd = skills.iter().find(|s| s.name == "tdd").unwrap();
        assert_eq!(tdd.scope, SkillScope::Global);
        assert_eq!(tdd.name, "tdd");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn launch_spec_formats_agy_claude_copilot_for_no_gatilho_and_immediate() {
        let ctx = DiscoveredContext {
            id: "workspace:devops-hub".into(),
            name: "DevOps-Hub".into(),
            root_name: "Workspace".into(),
            root_path: PathBuf::from("/tmp/Workspace"),
            path: PathBuf::from("/tmp/Workspace/DevOps-Hub"),
            is_hub: true,
            is_folder: false,
            color: CustomColor::Blue,
            git_branch: None,
            context_files: ContextFilePresence::default(),
            sub_repos: Vec::new(),
        };
        let skill = DiscoveredSkill {
            name: "log-inspector".into(),
            description: "Logs".into(),
            scope: SkillScope::SharedHub,
            skill_md_path: PathBuf::from("/tmp/Workspace/Shared-Hub/skills/log-inspector/SKILL.md"),
        };

        let agy_staged = build_launch_spec(
            &ctx,
            None,
            &skill,
            AgentProfile::Agy,
            TriggerMode::NoGatilho,
        );
        assert!(agy_staged.submit);
        assert_eq!(agy_staged.command, "agy");
        let agy_draft = agy_staged.draft.as_deref().expect("agy draft prompt");
        assert!(agy_draft.contains("log-inspector"));
        assert!(agy_draft.ends_with(": "));

        let claude_now = build_launch_spec(
            &ctx,
            None,
            &skill,
            AgentProfile::Claude,
            TriggerMode::Immediate,
        );
        assert!(claude_now.submit);
        assert!(claude_now.command.starts_with("claude "));
        assert!(!claude_now.command.ends_with(": \""));
        assert!(claude_now.draft.is_none());

        let copilot_staged = build_launch_spec(
            &ctx,
            Some(Path::new("/tmp/Workspace/DevOps-Hub/repos/gitops")),
            &skill,
            AgentProfile::Copilot,
            TriggerMode::NoGatilho,
        );
        assert!(copilot_staged.submit);
        assert_eq!(copilot_staged.command, "copilot");
        let copilot_draft = copilot_staged
            .draft
            .as_deref()
            .expect("copilot draft prompt");
        assert!(copilot_draft.contains("log-inspector"));
        assert!(copilot_draft.ends_with(": "));
        assert_eq!(
            copilot_staged.cwd,
            PathBuf::from("/tmp/Workspace/DevOps-Hub/repos/gitops")
        );
    }

    #[test]
    fn folder_manager_validates_names_creates_templates_and_rejects_traversal() {
        let dir = temp_test_dir("folders");
        let root = dir.join("Workspace");
        fs::create_dir_all(&root).unwrap();

        for bad in [
            "",
            ".",
            "..",
            "../evil",
            "a/b",
            "a\\b",
            "_secret",
            ".hidden",
            "_keys",
            "__TO_REVIEW",
            "Deprecated",
        ] {
            assert!(
                validate_context_name(&root, bad).is_err(),
                "expected '{bad}' to fail validation"
            );
        }

        let created = create_context(&CreateContextRequest {
            root_path: root.clone(),
            name: "Observability-Hub".into(),
            init_git: true,
            create_agents_md: true,
            create_context_md: true,
        })
        .expect("valid hub creation should succeed");

        assert!(created.is_dir());
        assert!(created.join(".git").is_dir());
        assert!(created.join("AGENTS.md").is_file());
        assert!(created.join("CONTEXT.md").is_file());
        assert!(validate_context_name(&root, "observability-hub").is_err());

        let (claude_path, claude_body) = scaffold_or_write_context_file(
            &created,
            "Observability-Hub",
            ContextFileKind::ClaudeMd,
            None,
        )
        .unwrap();
        assert_eq!(claude_path.file_name().unwrap(), "CLAUDE.md");
        assert_eq!(claude_body, "@AGENTS.md\n");

        // Idempotency: scaffold with None must preserve custom edits
        fs::write(&claude_path, "@AGENTS.md\n# Custom\n").unwrap();
        let (_, preserved) = scaffold_or_write_context_file(
            &created,
            "Observability-Hub",
            ContextFileKind::ClaudeMd,
            None,
        )
        .unwrap();
        assert_eq!(preserved, "@AGENTS.md\n# Custom\n");

        let read_back = read_context_file(&created, ContextFileKind::ClaudeMd).unwrap();
        assert_eq!(read_back, "@AGENTS.md\n# Custom\n");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn filter_contexts_matches_name_root_and_sub_repos() {
        let dir = temp_test_dir("filter-ctx");
        let root = dir.join("Workspace");
        fs::create_dir_all(root.join("DevOps-Hub/repos/gitops-cluster/.git")).unwrap();
        fs::create_dir_all(root.join("Infra-Hub/repos/observability/.git")).unwrap();
        let roots = vec![ContextRoot {
            path: root.to_string_lossy().into_owned(),
            hub_mode: true,
            enabled: true,
            kind: RootKind::Scan,
        }];
        let catalog = discover_catalog(&roots, false);
        assert_eq!(filter_contexts(&catalog.contexts, "").len(), 2);
        let by_repo = filter_contexts(&catalog.contexts, "gitops-cluster");
        assert_eq!(by_repo.len(), 1);
        assert_eq!(by_repo[0].name, "DevOps-Hub");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn root_context_and_skill_target_prefer_hub_or_workspace_root() {
        let dir = temp_test_dir("root-skill-target");
        let root = dir.join("Workspace");
        fs::create_dir_all(root.join("Platform-Hub/.claude/skills/api-rfc")).unwrap();
        fs::write(root.join("AGENTS.md"), "# Workspace Root\n").unwrap();
        fs::write(
            root.join("Platform-Hub/.claude/skills/api-rfc/SKILL.md"),
            "---\nname: api-rfc\ndescription: API RFC\n---\n",
        )
        .unwrap();

        let roots = vec![ContextRoot {
            path: root.to_string_lossy().into_owned(),
            hub_mode: true,
            enabled: true,
            kind: RootKind::Scan,
        }];
        let catalog = discover_catalog(&roots, false);
        assert_eq!(catalog.contexts[0].name, "Workspace");
        assert_eq!(catalog.contexts[0].path, root);
        assert_eq!(catalog.contexts[1].name, "Platform-Hub");

        let platform_skill = DiscoveredSkill {
            name: "api-rfc".into(),
            description: "API RFC".into(),
            scope: SkillScope::Hub,
            skill_md_path: root.join("Platform-Hub/.claude/skills/api-rfc/SKILL.md"),
        };
        let resolved_hub = resolve_skill_target_context(
            None,
            &platform_skill,
            &catalog,
            &roots,
            PathBuf::from("/tmp/fallback"),
        );
        assert_eq!(resolved_hub.path, root.join("Platform-Hub"));

        let global_skill = DiscoveredSkill {
            name: "tdd".into(),
            description: "TDD".into(),
            scope: SkillScope::Global,
            skill_md_path: dir.join(".agents/skills/tdd/SKILL.md"),
        };
        let resolved_root = resolve_skill_target_context(
            None,
            &global_skill,
            &catalog,
            &roots,
            PathBuf::from("/tmp/fallback"),
        );
        assert_eq!(resolved_root.path, root);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detect_available_agents_finds_executables_in_local_bin() {
        let dir = temp_test_dir("bins");
        let bin_dir = dir.join(".local/bin");
        fs::create_dir_all(&bin_dir).unwrap();
        for name in ["agy", "claude", "copilot"] {
            let p = bin_dir.join(name);
            fs::write(&p, "#!/bin/sh\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        let avail = detect_available_agents(&dir, Some(""));
        assert!(avail.is_available(AgentProfile::Agy));
        assert!(avail.is_available(AgentProfile::Claude));
        assert!(avail.is_available(AgentProfile::Copilot));
        assert!(!avail.is_available(AgentProfile::OpenCode));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspace_hubs_and_skills_scan_cleanly() {
        let dir = temp_test_dir("workspace-scan");
        let workspace = dir.join("Workspace");
        let fake_global = dir.join("global-skills");
        fs::create_dir_all(workspace.join("Cloud-Hub")).unwrap();
        fs::write(workspace.join("Cloud-Hub/AGENTS.md"), "# Cloud Hub\n").unwrap();
        fs::create_dir_all(workspace.join("Shared-Hub/skills/log-inspector")).unwrap();
        fs::write(
            workspace.join("Shared-Hub/skills/log-inspector/SKILL.md"),
            "---\nname: log-inspector\ndescription: Inspects cluster logs\n---\n",
        )
        .unwrap();
        fs::create_dir_all(&fake_global).unwrap();

        let roots = vec![ContextRoot {
            path: workspace.to_string_lossy().into_owned(),
            hub_mode: true,
            enabled: true,
            kind: RootKind::Scan,
        }];
        let catalog = discover_catalog(&roots, false);
        assert!(
            catalog.contexts.iter().any(|c| c.name == "Shared-Hub"),
            "expected Shared-Hub in Workspace catalog"
        );
        assert!(
            catalog.contexts.iter().any(|c| c.name == "Cloud-Hub"),
            "expected Cloud-Hub in Workspace catalog"
        );
        let skills = discover_skills_for_context(catalog.contexts.first(), &roots, &[fake_global]);
        assert!(!skills.is_empty(), "expected skills to be discovered");
        let filtered = filter_skills(&skills, "log-inspector");
        assert!(
            filtered.iter().any(|s| s.name == "log-inspector"),
            "expected log-inspector skill in Workspace skills"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn context_colors_and_ordering_persist_and_apply() {
        let dir = temp_test_dir("hub-prefs");
        let cfg_path = dir.join("ai_contexts.json");
        let mut cfg = ContextConfig::default();
        cfg.context_colors
            .insert("root:b".to_string(), "red".to_string());
        cfg.context_order = vec![
            "root:c".to_string(),
            "root:a".to_string(),
            "root:b".to_string(),
        ];
        cfg.save_to(&cfg_path).unwrap();

        let reloaded = ContextConfig::load_from(&cfg_path, &dir);
        assert_eq!(
            reloaded.context_colors.get("root:b").map(String::as_str),
            Some("red")
        );
        assert_eq!(reloaded.context_order, cfg.context_order);

        let make_ctx = |id: &str, name: &str| DiscoveredContext {
            id: id.to_string(),
            name: name.to_string(),
            root_name: "root".to_string(),
            root_path: dir.clone(),
            path: dir.join(name),
            is_hub: true,
            is_folder: false,
            git_branch: None,
            context_files: ContextFilePresence::default(),
            sub_repos: Vec::new(),
            color: deterministic_color(name),
        };
        let mut catalog = ContextCatalog {
            contexts: vec![
                make_ctx("root:a", "Alpha-Hub"),
                make_ctx("root:b", "Beta-Hub"),
                make_ctx("root:c", "Gamma-Hub"),
                make_ctx("root:d", "Delta-Hub"),
            ],
        };

        apply_context_preferences(&mut catalog, &reloaded);
        let ids: Vec<&str> = catalog.contexts.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["root:c", "root:a", "root:b", "root:d"]);
        assert_eq!(catalog.contexts[2].color, CustomColor::Red);

        let cur: Vec<String> = ids.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(
            reorder_context_ids(&cur, "root:b", ContextOrderOp::Up),
            vec!["root:c", "root:b", "root:a", "root:d"]
        );
        assert_eq!(
            reorder_context_ids(&cur, "root:b", ContextOrderOp::Down),
            vec!["root:c", "root:a", "root:d", "root:b"]
        );
        assert_eq!(
            reorder_context_ids(&cur, "root:b", ContextOrderOp::ToTop),
            vec!["root:b", "root:c", "root:a", "root:d"]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    fn folder_root(path: &Path) -> ContextRoot {
        ContextRoot {
            path: path.to_string_lossy().into_owned(),
            hub_mode: false,
            enabled: true,
            kind: RootKind::Folder,
        }
    }

    fn empty_config() -> ContextConfig {
        ContextConfig::with_roots(Vec::new())
    }

    #[test]
    fn old_config_without_new_fields_loads_with_defaults() {
        let dir = temp_test_dir("old-config");
        let path = dir.join("ai_contexts.json");
        fs::write(
            &path,
            r#"{"roots":[{"path":"/tmp/x","hub_mode":true,"enabled":true}],"context_order":["a:b"]}"#,
        )
        .unwrap();
        let cfg = ContextConfig::load_from(&path, &dir);
        assert_eq!(cfg.roots.len(), 1);
        assert_eq!(cfg.roots[0].kind, RootKind::Scan);
        assert_eq!(cfg.context_order, vec!["a:b".to_string()]);
        assert!(cfg.context_aliases.is_empty());
        assert!(cfg.context_groups.is_empty());
        assert!(cfg.context_group_of.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn folder_root_yields_single_context_without_scanning_children() {
        let dir = temp_test_dir("folder-root");
        let first = dir.join("a/Stuff");
        let second = dir.join("b/Stuff");
        fs::create_dir_all(first.join("Child-Hub/repo/.git")).unwrap();
        fs::write(first.join("Child-Hub/AGENTS.md"), "x").unwrap();
        fs::write(first.join("CLAUDE.md"), "x").unwrap();
        fs::create_dir_all(&second).unwrap();

        let catalog = discover_catalog(&[folder_root(&first), folder_root(&second)], false);
        assert_eq!(catalog.contexts.len(), 2);
        let ctx = &catalog.contexts[0];
        assert_eq!(ctx.id, folder_context_id(&first));
        assert_eq!(ctx.name, "Stuff");
        assert_eq!(ctx.path, first);
        assert_eq!(ctx.root_path, first);
        assert!(!ctx.is_hub);
        assert!(ctx.context_files.claude_md);
        assert!(ctx.sub_repos.is_empty());
        assert_ne!(catalog.contexts[1].id, ctx.id);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skills_skip_folder_roots() {
        let dir = temp_test_dir("folder-skills");
        let skill = dir.join(".claude/skills/demo");
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), "---\nname: demo\n---\n").unwrap();

        let mut root = folder_root(&dir);
        assert!(discover_skills_for_context(None, std::slice::from_ref(&root), &[]).is_empty());
        root.kind = RootKind::Scan;
        assert_eq!(discover_skills_for_context(None, &[root], &[]).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_root_path_dedupes_and_reenables() {
        let dir = temp_test_dir("add-root");
        let hub = dir.join("Work");
        fs::create_dir_all(hub.join("Cloud-Hub")).unwrap();
        let plain = dir.join("plain");
        fs::create_dir_all(plain.join("Other-Hub")).unwrap();

        let mut cfg = empty_config();
        assert_eq!(
            cfg.add_root_path(&hub, RootKind::Scan),
            AddRootOutcome::Added
        );
        assert!(cfg.roots[0].hub_mode);
        assert_eq!(
            cfg.add_root_path(&hub.join("Cloud-Hub/.."), RootKind::Folder),
            AddRootOutcome::AlreadyPresent
        );
        assert_eq!(cfg.roots[0].kind, RootKind::Scan);
        assert_eq!(cfg.folder_root_index_for(&hub), None);

        cfg.roots[0].enabled = false;
        assert_eq!(
            cfg.add_root_path(&hub, RootKind::Scan),
            AddRootOutcome::ReEnabled
        );
        assert!(cfg.roots[0].enabled);

        assert_eq!(
            cfg.add_root_path(&plain, RootKind::Folder),
            AddRootOutcome::Added
        );
        assert!(!cfg.roots[1].hub_mode);
        assert_eq!(cfg.roots.len(), 2);
        assert_eq!(cfg.folder_root_index_for(&plain), Some(1));
        assert_eq!(
            scan_roots(&cfg.roots),
            std::slice::from_ref(&cfg.roots[0]).to_vec()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn groups_create_rename_delete_assign_roundtrip() {
        let dir = temp_test_dir("groups");
        let path = dir.join("ai_contexts.json");
        let mut cfg = ContextConfig::with_roots(vec![folder_root(&dir)]);

        let a = cfg.create_group(" My Work ");
        let b = cfg.create_group("My Work");
        assert_eq!(a, "g-my-work");
        assert_eq!(b, "g-my-work-2");
        assert_eq!(cfg.context_groups[0].name, "My Work");

        cfg.rename_group(&a, " Clients ");
        cfg.rename_group(&a, "   ");
        cfg.assign_context_group("r:one", Some(&a));
        cfg.assign_context_group("r:two", Some(&b));
        cfg.assign_context_group("r:one", Some("g-missing"));
        cfg.toggle_group_collapsed(&a);
        cfg.set_context_alias("r:one", Some("  Uno ".into()));
        cfg.save_to(&path).unwrap();

        let mut loaded = ContextConfig::load_from(&path, &dir);
        assert_eq!(loaded, cfg);
        assert_eq!(loaded.context_groups[0].name, "Clients");
        assert!(loaded.context_groups[0].collapsed);
        assert_eq!(loaded.context_group_of.get("r:one"), Some(&a));
        assert_eq!(loaded.context_aliases.get("r:one").unwrap(), "Uno");

        loaded.delete_group(&a);
        assert_eq!(loaded.context_groups.len(), 1);
        assert!(!loaded.context_group_of.contains_key("r:one"));
        assert_eq!(loaded.context_group_of.get("r:two"), Some(&b));
        loaded.assign_context_group("r:two", None);
        assert!(loaded.context_group_of.is_empty());
        loaded.set_context_alias("r:one", Some("  ".into()));
        assert!(loaded.context_aliases.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn alias_applies_in_preferences_and_keeps_color() {
        let dir = temp_test_dir("alias");
        let folder = dir.join("original");
        fs::create_dir_all(&folder).unwrap();
        let mut catalog = discover_catalog(&[folder_root(&folder)], false);
        let id = catalog.contexts[0].id.clone();
        let color = catalog.contexts[0].color;

        let mut cfg = empty_config();
        cfg.set_context_alias(&id, Some("Renamed".into()));
        apply_context_preferences(&mut catalog, &cfg);
        apply_context_preferences(&mut catalog, &cfg);
        assert_eq!(catalog.contexts[0].name, "Renamed");
        assert_eq!(catalog.contexts[0].color, color);

        cfg.set_context_alias(&id, None);
        apply_context_preferences(&mut catalog, &cfg);
        assert_eq!(catalog.contexts[0].name, "original");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidebar_rows_orders_groups_collapsed_and_search() {
        let mut cfg = empty_config();
        let first = cfg.create_group("First");
        let second = cfg.create_group("Second");
        let empty = cfg.create_group("Empty");
        cfg.assign_context_group("c", Some(&first));
        cfg.assign_context_group("a", Some(&second));
        cfg.assign_context_group("d", Some(&first));
        cfg.assign_context_group("stale", Some(&first));
        cfg.context_group_of.insert("b".into(), "g-gone".into());
        cfg.toggle_group_collapsed(&second);
        let ids: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();

        let group = |id: &str, name: &str, collapsed, count| SidebarRowSpec::Group {
            id: id.to_string(),
            name: name.to_string(),
            collapsed,
            count,
        };
        let row = |id: &str, grouped| SidebarRowSpec::Context {
            id: id.to_string(),
            grouped,
        };

        assert_eq!(
            sidebar_rows(&ids, &cfg, false),
            vec![
                group(&first, "First", false, 2),
                row("c", true),
                row("d", true),
                group(&second, "Second", true, 1),
                group(&empty, "Empty", false, 0),
                row("b", false),
            ]
        );
        assert_eq!(
            sidebar_rows(&ids, &cfg, true),
            vec![
                group(&first, "First", false, 2),
                row("c", true),
                row("d", true),
                group(&second, "Second", false, 1),
                row("a", true),
                row("b", false),
            ]
        );
    }

    #[test]
    fn folder_ids_are_stable_and_removal_purges_preferences() {
        let dir = temp_test_dir("folder-ids");
        let (a, b) = (dir.join("a/Notes"), dir.join("b/Notes"));
        fs::create_dir_all(&a).unwrap();
        fs::create_dir_all(&b).unwrap();
        let mut cfg = ContextConfig {
            roots: Vec::new(),
            ..ContextConfig::default()
        };
        cfg.add_root_path(&a, RootKind::Folder);
        cfg.add_root_path(&b, RootKind::Folder);
        let (id_a, id_b) = (folder_context_id(&a), folder_context_id(&b));
        assert_ne!(id_a, id_b);
        cfg.set_context_alias(&id_a, Some("A".into()));
        cfg.context_colors.insert(id_a.clone(), "blue".into());
        cfg.context_order = vec![id_a.clone(), id_b.clone()];
        let gid = cfg.create_group("Work");
        cfg.assign_context_group(&id_a, Some(&gid));

        cfg.remove_root(0);

        assert!(cfg.context_aliases.is_empty());
        assert!(cfg.context_colors.is_empty());
        assert!(cfg.context_group_of.is_empty());
        assert_eq!(cfg.context_order, vec![id_b.clone()]);
        assert_eq!(discover_catalog(&cfg.roots, false).contexts[0].id, id_b);
    }

    #[test]
    fn folder_matching_a_scanned_context_is_not_duplicated_and_is_no_skill_fallback() {
        let dir = temp_test_dir("folder-dedupe");
        let scan = dir.join("scan");
        let child = scan.join("child");
        let lone = dir.join("lone");
        fs::create_dir_all(&child).unwrap();
        fs::create_dir_all(&lone).unwrap();
        let mut cfg = ContextConfig {
            roots: Vec::new(),
            ..ContextConfig::default()
        };
        cfg.add_root_path(&lone, RootKind::Folder);
        cfg.add_root_path(&child, RootKind::Folder);
        cfg.add_root_path(&scan, RootKind::Scan);
        let catalog = discover_catalog(&cfg.roots, false);
        assert_eq!(catalog.contexts.len(), 2);
        assert!(catalog.contexts[0].is_folder);
        assert!(!catalog.contexts[1].is_folder);

        let skill = DiscoveredSkill {
            name: "s".into(),
            description: String::new(),
            scope: SkillScope::Global,
            skill_md_path: dir.join("elsewhere/SKILL.md"),
        };
        let target = resolve_skill_target_context(None, &skill, &catalog, &cfg.roots, dir.clone());
        assert!(!target.is_folder);
    }

    #[test]
    fn reorder_stays_inside_the_group_segment() {
        let ids: Vec<String> = ["a", "g1", "b", "g2"].map(String::from).to_vec();
        let mut cfg = ContextConfig::default();
        let gid = cfg.create_group("Work");
        cfg.assign_context_group("g1", Some(&gid));
        cfg.assign_context_group("g2", Some(&gid));

        let siblings = cfg.sibling_ids(&ids, "g2");
        assert_eq!(
            reorder_among_siblings(&ids, &siblings, "g2", ContextOrderOp::ToTop),
            ["a", "g2", "b", "g1"]
        );
        let siblings = cfg.sibling_ids(&ids, "a");
        assert_eq!(
            reorder_among_siblings(&ids, &siblings, "a", ContextOrderOp::Down),
            ["b", "g1", "a", "g2"]
        );
    }

    fn ids(raw: &[&str]) -> Vec<String> {
        raw.iter().map(|s| s.to_string()).collect()
    }

    fn row_ids(rows: &[SidebarRowSpec]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                SidebarRowSpec::Group { id, count, .. } => format!("{id}({count})"),
                SidebarRowSpec::Context { id, .. } => id.clone(),
            })
            .collect()
    }

    #[test]
    fn hidden_contexts_leave_rows_counts_and_siblings_until_shown() {
        let all = ids(&["a", "b", "c"]);
        let mut cfg = ContextConfig::default();
        let gid = cfg.create_group("Work");
        cfg.assign_context_group("a", Some(&gid));
        cfg.assign_context_group("b", Some(&gid));
        cfg.set_context_hidden("a", true);
        cfg.set_context_hidden("c", true);

        assert_eq!(
            row_ids(&sidebar_rows(&all, &cfg, false)),
            ["g-work(1)", "b"]
        );
        assert_eq!(cfg.sibling_ids(&all, "b"), ["b"]);
        let json = serde_json::to_string(&cfg).unwrap();
        let loaded: ContextConfig = serde_json::from_str(&json).unwrap();
        assert!(loaded.is_hidden("a"));

        cfg.set_context_hidden("a", false);
        assert_eq!(cfg.sibling_ids(&all, "b"), ["a", "b"]);
    }

    #[test]
    fn removing_a_folder_root_forgets_that_it_was_hidden() {
        let dir = temp_test_dir("folder-hidden");
        let mut cfg = ContextConfig {
            roots: Vec::new(),
            ..ContextConfig::default()
        };
        cfg.add_root_path(&dir, RootKind::Folder);
        cfg.set_context_hidden(&folder_context_id(&dir), true);
        cfg.remove_root(0);
        assert!(cfg.hidden_contexts.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dropping_a_context_places_it_and_adopts_the_target_segment() {
        let all = ids(&["a", "b", "c", "d"]);
        let mut cfg = ContextConfig::default();
        let gid = cfg.create_group("Work");
        cfg.assign_context_group("c", Some(&gid));

        assert!(cfg.drop_context(&all, "d", DropTarget::Context("a")));
        assert_eq!(cfg.context_order, ["d", "a", "b", "c"]);
        assert!(cfg.drop_context(&all, "a", DropTarget::Context("d")));
        assert_eq!(cfg.context_order, ["b", "c", "d", "a"]);

        assert!(cfg.drop_context(&all, "a", DropTarget::Context("c")));
        assert_eq!(cfg.context_order, ["b", "a", "c", "d"]);
        assert_eq!(cfg.effective_group("a"), Some(gid.as_str()));

        assert!(cfg.drop_context(&all, "c", DropTarget::Context("b")));
        assert_eq!(cfg.effective_group("c"), None);

        assert!(!cfg.drop_context(&all, "a", DropTarget::Context("a")));
        assert!(!cfg.drop_context(&all, "a", DropTarget::Group("missing")));
    }

    #[test]
    fn dropping_on_a_group_header_appends_to_that_group() {
        let all = ids(&["a", "b", "c", "d"]);
        let mut cfg = ContextConfig::default();
        let gid = cfg.create_group("Work");
        cfg.assign_context_group("b", Some(&gid));

        assert!(cfg.drop_context(&all, "d", DropTarget::Group(&gid)));
        assert_eq!(cfg.context_order, ["a", "b", "d", "c"]);
        assert_eq!(cfg.effective_group("d"), Some(gid.as_str()));
    }

    #[test]
    fn groups_reorder_by_menu_and_by_drop() {
        let mut cfg = ContextConfig::default();
        let (a, b, c) = (
            cfg.create_group("a"),
            cfg.create_group("b"),
            cfg.create_group("c"),
        );
        let order = |cfg: &ContextConfig| -> Vec<String> {
            cfg.context_groups.iter().map(|g| g.id.clone()).collect()
        };
        cfg.reorder_group(&c, ContextOrderOp::ToTop);
        assert_eq!(order(&cfg), [c.clone(), a.clone(), b.clone()]);
        cfg.reorder_group(&c, ContextOrderOp::Down);
        assert_eq!(order(&cfg), [a.clone(), c.clone(), b.clone()]);
        cfg.reorder_group(&b, ContextOrderOp::Up);
        assert_eq!(order(&cfg), [a.clone(), b.clone(), c.clone()]);
        cfg.reorder_group(&a, ContextOrderOp::ToBottom);
        assert_eq!(order(&cfg), [b.clone(), c.clone(), a.clone()]);
        cfg.move_group_before(&a, &b);
        assert_eq!(order(&cfg), [a.clone(), b.clone(), c.clone()]);
        cfg.move_group_before(&a, &c);
        assert_eq!(order(&cfg), [b, a, c]);
    }
}
