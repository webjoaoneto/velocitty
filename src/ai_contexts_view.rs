//! Sidebar panel listing AI contexts, sessions and skills.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui::{
    ClipboardItem, Context, CursorStyle, FocusHandle, KeyDownEvent, MouseButton, PathPromptOptions,
    Pixels, Point, SharedString, Window, div, prelude::*, px, svg,
};

use crate::ai_contexts::{
    AddRootOutcome, AgentProfile, AvailableAgents, ContextCatalog, ContextConfig, ContextFileKind,
    ContextOrderOp, CreateContextRequest, DiscoveredContext, DiscoveredSkill, DropTarget,
    LaunchSpec, RootKind, SidebarRowSpec, SkillScope, TriggerMode, apply_context_preferences,
    build_agent_bare_command, build_launch_spec, create_context, default_global_skill_roots,
    detect_available_agents, deterministic_color, discover_catalog, discover_skills_for_context,
    drop_lands_after, expand_tilde, filter_contexts, filter_skills, read_context_file,
    reorder_among_siblings, resolve_cli_context, resolve_skill_target_context,
    scaffold_or_write_context_file, scan_roots, sidebar_rows, validate_context_name,
};
use crate::app_state::AppState;
use crate::config::home_dir;
use crate::i18n::tr;
use crate::palette::{CustomColor, PaletteScheme, RgbColor};
use crate::shell::format_with_tilde;
use crate::terminal_view::{AgentActivity, AiContextTabInit};
use crate::text_input::TextInput;
use crate::window::{ContextMenuTarget, ResizeDrag, TermWindow};
use crate::workspace_sessions::{
    SessionBucket, WorkspaceSessionRecord, classify_dormant_record, format_relative_age,
    normalize_subtopic, now_ms,
};

#[derive(Clone)]
struct DraggedContext {
    id: String,
    name: String,
    index: usize,
    group: Option<String>,
}

#[derive(Clone)]
struct DraggedGroup {
    id: String,
    name: String,
}

struct DragLabel {
    name: String,
    offset: gpui::Point<Pixels>,
    fg: gpui::Hsla,
    bg: gpui::Hsla,
}

impl Render for DragLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().pl(self.offset.x).pt(self.offset.y).child(
            div()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(self.bg)
                .border_1()
                .border_color(self.fg.opacity(0.3))
                .shadow_lg()
                .text_xs()
                .text_color(self.fg)
                .child(self.name.clone()),
        )
    }
}

pub enum NamePromptKind {
    RenameContext(String),
    NewGroup { assign: Option<String> },
    RenameGroup(String),
}

pub struct NamePromptState {
    pub kind: NamePromptKind,
    pub input: gpui::Entity<TextInput>,
    pub name: String,
}

pub struct NewContextModalState {
    pub root_index: usize,
    pub name_input: EntityState,
    pub name: String,
    pub init_git: bool,
    pub create_agents_md: bool,
    pub create_context_md: bool,
    pub error: Option<String>,
}

type EntityState = gpui::Entity<TextInput>;

pub struct SkillLauncherState {
    pub search_input: gpui::Entity<TextInput>,
    pub query: String,
    pub selected_index: usize,
}

pub struct DocDrawerState {
    pub context_name: String,
    pub kind: ContextFileKind,
    pub file_path: PathBuf,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarSessionsTab {
    #[default]
    Open,
    Pinned,
    History,
}

#[derive(Clone)]
struct SidebarSessionItem {
    tab_idx: usize,
    tab_id: u64,
    workspace_session_id: Option<String>,
    title: String,
    color: CustomColor,
    pinned: bool,
    subtopic: Option<String>,
    agent_profile: Option<AgentProfile>,
    context_pct: Option<u8>,
    activity: AgentActivity,
    pane_count: usize,
    last_active_at_ms: u64,
    context_id: Option<String>,
    context_name: Option<String>,
}

pub struct AiContextsPanelState {
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    pub sessions_height: f32,
    pub sessions_tab: SidebarSessionsTab,
    pub skills_height: f32,
    pub selected_context_id: Option<String>,
    pub catalog: ContextCatalog,
    pub skills: Vec<DiscoveredSkill>,
    pub skills_context_id: Option<String>,
    pub available_agents: AvailableAgents,
    pub selected_agent: AgentProfile,
    pub show_non_hub_folders: bool,
    pub scan_generation: u64,
    pub skills_generation: u64,
    pub is_scanning: bool,
    pub skills_section_open: bool,
    pub collapsed_subtopics: HashSet<String>,
    pub collapsed_skill_groups: HashSet<SkillScope>,
    pub notice: Option<String>,
    pub context_search: gpui::Entity<TextInput>,
    pub search_query: String,
    pub roots_popover_open: bool,
    pub add_menu: Option<Point<Pixels>>,
    pub add_menu_focus: FocusHandle,
    pub new_root_input: gpui::Entity<TextInput>,
    pub new_root_text: String,
    pub new_root_hub_mode: bool,
    pub new_context_modal: Option<NewContextModalState>,
    pub name_prompt: Option<NamePromptState>,
    pub skill_launcher: Option<SkillLauncherState>,
    pub doc_drawer: Option<DocDrawerState>,
    pub pending_cli_context: Option<String>,
    pub cli_launch_applied: bool,
}

impl AiContextsPanelState {
    pub fn new(scheme: &PaletteScheme, cx: &mut Context<TermWindow>) -> Self {
        let (
            sidebar_open,
            sidebar_width,
            sessions_height,
            skills_height,
            show_non_hub_folders,
            selected_agent,
            cli_context,
            warnings,
        ) = {
            let state = cx.global::<AppState>();
            let cfg = &state.ai_context_config;
            (
                cfg.sidebar_open,
                cfg.sidebar_width.clamp(200.0, 520.0),
                cfg.sessions_height.clamp(120.0, 560.0),
                cfg.skills_height.clamp(110.0, 460.0),
                cfg.show_non_hub_folders,
                state.effective_agent_profile(),
                state.cli_context_query.clone(),
                state.cli_warnings.clone(),
            )
        };

        let weak = cx.weak_entity();
        let context_search = cx.new(|cx| {
            let mut input = TextInput::new("Search sessions & contexts...", cx);
            apply_input_scheme(&mut input, scheme);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.ai_panel.search_query = text;
                            cx.notify();
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
        });

        let new_root_input = cx.new(|cx| {
            let mut input = TextInput::new("~/Projects/...", cx);
            apply_input_scheme(&mut input, scheme);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.to_string();
                        let _ = weak.update(cx, |this, _| {
                            this.ai_panel.new_root_text = text;
                        });
                    }
                })
                .on_submit({
                    let weak = weak.clone();
                    move |text, _, _, cx| {
                        let text = text.to_string();
                        let weak = weak.clone();
                        // Defer out of TextInput's update borrow so add_ai_context_root
                        // never double-leases `new_root_input`.
                        cx.defer(move |cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.ai_panel.new_root_text = text;
                                this.add_ai_context_root(cx);
                            });
                        });
                    }
                })
        });

        let path_env = std::env::var("PATH").ok();
        let available_agents = detect_available_agents(&home_dir(), path_env.as_deref());
        let notice = warnings.first().cloned();

        Self {
            sidebar_open,
            sidebar_width,
            sessions_height,
            sessions_tab: SidebarSessionsTab::Open,
            skills_height,
            selected_context_id: None,
            catalog: ContextCatalog::default(),
            skills: Vec::new(),
            skills_context_id: None,
            available_agents,
            selected_agent,
            show_non_hub_folders,
            scan_generation: 0,
            skills_generation: 0,
            is_scanning: false,
            skills_section_open: true,
            collapsed_subtopics: HashSet::new(),
            collapsed_skill_groups: HashSet::new(),
            notice,
            context_search,
            search_query: String::new(),
            roots_popover_open: false,
            add_menu: None,
            add_menu_focus: cx.focus_handle(),
            new_root_input,
            new_root_text: String::new(),
            new_root_hub_mode: false,
            new_context_modal: None,
            name_prompt: None,
            skill_launcher: None,
            doc_drawer: None,
            pending_cli_context: cli_context,
            cli_launch_applied: false,
        }
    }

    pub fn sync_input_colors(&mut self, scheme: &PaletteScheme, cx: &mut gpui::App) {
        self.context_search.update(cx, |input, cx| {
            apply_input_scheme(input, scheme);
            cx.notify();
        });
        self.new_root_input.update(cx, |input, cx| {
            apply_input_scheme(input, scheme);
            cx.notify();
        });
        if let Some(modal) = &self.new_context_modal {
            modal.name_input.update(cx, |input, cx| {
                apply_input_scheme(input, scheme);
                cx.notify();
            });
        }
        if let Some(prompt) = &self.name_prompt {
            prompt.input.update(cx, |input, cx| {
                apply_input_scheme(input, scheme);
                cx.notify();
            });
        }
        if let Some(launcher) = &self.skill_launcher {
            launcher.search_input.update(cx, |input, cx| {
                apply_input_scheme(input, scheme);
                cx.notify();
            });
        }
    }

    pub fn active_context(&self) -> Option<&DiscoveredContext> {
        let id = self.selected_context_id.as_deref()?;
        self.catalog.contexts.iter().find(|c| c.id == id)
    }

    pub fn has_blocking_overlay(&self) -> bool {
        self.roots_popover_open
            || self.add_menu.is_some()
            || self.new_context_modal.is_some()
            || self.name_prompt.is_some()
            || self.skill_launcher.is_some()
            || self.doc_drawer.is_some()
    }
}

fn apply_input_scheme(input: &mut TextInput, scheme: &PaletteScheme) {
    input.apply_colors(
        scheme.foreground.to_hsla(),
        scheme.background.to_hsla(),
        scheme.foreground.to_rgba(0.18),
        scheme.remote.to_hsla(),
    );
}

fn chip_bg(fg: gpui::Hsla, active: bool, accent: RgbColor) -> gpui::Hsla {
    if active {
        accent.to_hsla()
    } else {
        fg.opacity(0.10)
    }
}

impl TermWindow {
    pub fn start_ai_catalog_scan(&mut self, cx: &mut Context<Self>) {
        let (roots, _) = cx.global::<AppState>().effective_ai_roots();
        let show_non_hub = self.ai_panel.show_non_hub_folders;
        self.ai_panel.scan_generation = self.ai_panel.scan_generation.wrapping_add(1);
        let gen_id = self.ai_panel.scan_generation;
        self.ai_panel.is_scanning = true;
        cx.notify();

        cx.spawn(async move |weak, cx| {
            let catalog = cx
                .background_executor()
                .spawn(async move { discover_catalog(&roots, show_non_hub) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.ai_panel.scan_generation != gen_id {
                    return;
                }
                this.ai_panel.is_scanning = false;
                let mut catalog = catalog;
                apply_context_preferences(&mut catalog, &cx.global::<AppState>().ai_context_config);
                this.ai_panel.catalog = catalog;

                if let Some(id) = this.ai_panel.selected_context_id.clone()
                    && !this.ai_panel.catalog.contexts.iter().any(|c| c.id == id)
                {
                    this.ai_panel.selected_context_id = None;
                }

                if let Some(cli_query) = this.ai_panel.pending_cli_context.take() {
                    if let Some(found) = resolve_cli_context(&this.ai_panel.catalog, &cli_query) {
                        this.ai_panel.selected_context_id = Some(found.id.clone());
                    } else {
                        let msg = format!("Context '{cli_query}' not found; showing All Sessions.");
                        eprintln!("velocitty: {msg}");
                        this.ai_panel.notice = Some(msg);
                    }
                }

                if this.should_scan_skills(cx) {
                    this.start_ai_skills_scan(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn should_scan_skills(&self, cx: &gpui::App) -> bool {
        cx.global::<AppState>().settings.show_skills_sidebar
            || self.ai_panel.skill_launcher.is_some()
    }

    pub(crate) fn needs_skills_scan(&self) -> bool {
        self.ai_panel.skills.is_empty()
            || self.ai_panel.skills_context_id != self.ai_panel.selected_context_id
    }

    pub fn start_ai_skills_scan(&mut self, cx: &mut Context<Self>) {
        let (roots, _) = cx.global::<AppState>().effective_ai_roots();
        self.ai_panel.skills_context_id = self.ai_panel.selected_context_id.clone();
        let active_ctx = self.ai_panel.active_context().cloned();
        let global_roots = default_global_skill_roots(&home_dir());
        self.ai_panel.skills_generation = self.ai_panel.skills_generation.wrapping_add(1);
        let gen_id = self.ai_panel.skills_generation;

        cx.spawn(async move |weak, cx| {
            let skills = cx
                .background_executor()
                .spawn(async move {
                    discover_skills_for_context(active_ctx.as_ref(), &roots, &global_roots)
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.ai_panel.skills_generation != gen_id {
                    return;
                }
                this.ai_panel.skills = skills;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn on_ai_contexts_updated(&mut self, cx: &mut Context<Self>) {
        let cfg = cx.global::<AppState>().ai_context_config.clone();
        self.ai_panel.show_non_hub_folders = cfg.show_non_hub_folders;
        if cx.global::<AppState>().cli_agent_override.is_none() {
            self.ai_panel.selected_agent = cfg.selected_agent_profile;
        }
        self.start_ai_catalog_scan(cx);
    }

    pub fn toggle_context_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tty_only {
            return;
        }
        self.ai_panel.sidebar_open = !self.ai_panel.sidebar_open;
        let state = cx.global_mut::<AppState>();
        state.ai_context_config.sidebar_open = self.ai_panel.sidebar_open;
        state.ai_context_config.save();
        self.focus_active_terminal(window, cx);
        cx.notify();
    }

    pub fn focus_context_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view_mode = crate::window::ViewMode::Terminal;
        self.ai_panel.sidebar_open = true;
        self.ai_panel.add_menu = None;
        self.ai_panel.roots_popover_open = false;
        self.ai_panel.skill_launcher = None;
        self.ai_panel.name_prompt = None;
        let focus = self.ai_panel.context_search.read(cx).focus_handle.clone();
        focus.focus(window, cx);
        cx.notify();
    }

    pub fn open_skill_launcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai_panel.skill_launcher.is_some() {
            self.ai_panel.skill_launcher = None;
            self.focus_active_terminal(window, cx);
            cx.notify();
            return;
        }
        self.view_mode = crate::window::ViewMode::Terminal;
        self.ai_panel.add_menu = None;
        self.ai_panel.roots_popover_open = false;
        self.ai_panel.new_context_modal = None;
        self.ai_panel.name_prompt = None;
        self.ai_panel.doc_drawer = None;
        self.menu_open = false;
        self.customize = None;

        let weak = cx.weak_entity();
        let scheme = &self.scheme;
        let search_input = cx.new(|cx| {
            let mut input = TextInput::new(
                "Filter skills (Enter = open AI with skill, Shift+Enter = stage in prompt)...",
                cx,
            );
            apply_input_scheme(&mut input, scheme);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(launcher) = &mut this.ai_panel.skill_launcher {
                                launcher.query = text;
                                launcher.selected_index = 0;
                            }
                            cx.notify();
                        });
                    }
                })
                .on_submit({
                    let weak = weak.clone();
                    move |text, shift, window, cx| {
                        let text = text.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(launcher) = &mut this.ai_panel.skill_launcher {
                                launcher.query = text;
                            }
                            this.launch_selected_launcher_skill(shift, window, cx);
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.ai_panel.skill_launcher = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
        });
        let search_focus = search_input.read(cx).focus_handle.clone();
        self.ai_panel.skill_launcher = Some(SkillLauncherState {
            search_input,
            query: String::new(),
            selected_index: 0,
        });
        if self.needs_skills_scan() {
            self.start_ai_skills_scan(cx);
        }
        search_focus.focus(window, cx);
        cx.notify();
    }

    fn filtered_launcher_skills(&self) -> Vec<DiscoveredSkill> {
        let query = self
            .ai_panel
            .skill_launcher
            .as_ref()
            .map(|l| l.query.as_str())
            .unwrap_or("");
        filter_skills(&self.ai_panel.skills, query)
            .into_iter()
            .take(60)
            .cloned()
            .collect()
    }

    pub fn launch_selected_launcher_skill(
        &mut self,
        immediate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let filtered = self.filtered_launcher_skills();
        let idx = self
            .ai_panel
            .skill_launcher
            .as_ref()
            .map(|l| l.selected_index)
            .unwrap_or(0);
        let Some(skill) = filtered.get(idx).cloned() else {
            return;
        };
        self.ai_panel.skill_launcher = None;
        let mode = if immediate {
            TriggerMode::Immediate
        } else {
            TriggerMode::NoGatilho
        };
        self.launch_skill(&skill, mode, window, cx);
    }

    pub fn select_ai_agent(&mut self, agent: AgentProfile, cx: &mut Context<Self>) {
        self.ai_panel.selected_agent = agent;
        cx.notify();
    }

    pub fn set_default_ai_agent(&mut self, agent: AgentProfile, cx: &mut Context<Self>) {
        self.ai_panel.selected_agent = agent;
        {
            let state = cx.global_mut::<AppState>();
            state.cli_agent_override = None;
            state.ai_context_config.selected_agent_profile = agent;
            state.ai_context_config.save();
        }
        crate::app_state::notify_all_windows_workspace_sessions(cx);
        cx.notify();
    }

    pub fn select_ai_context(
        &mut self,
        context_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view_mode = crate::window::ViewMode::Terminal;
        self.ai_panel.selected_context_id = context_id.clone();
        self.ai_panel.doc_drawer = None;
        if let Some(cid) = context_id.as_deref() {
            if !self
                .visible_current_tab(cx)
                .is_some_and(|t| t.read(cx).ai_context_id.as_deref() == Some(cid))
                && let Some(first_idx) = self
                    .tabs
                    .iter()
                    .position(|t| t.read(cx).ai_context_id.as_deref() == Some(cid))
            {
                self.select_tab(first_idx, window, cx);
            } else {
                self.focus_active_terminal(window, cx);
                self.update_window_title(window, cx);
            }
        } else {
            self.focus_active_terminal(window, cx);
            self.update_window_title(window, cx);
        }
        if self.should_scan_skills(cx) {
            self.start_ai_skills_scan(cx);
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn open_or_focus_ai_context(
        &mut self,
        context_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_session = self
            .tabs
            .iter()
            .any(|t| t.read(cx).ai_context_id.as_deref() == Some(context_id.as_str()));
        if has_session {
            self.select_ai_context(Some(context_id), window, cx);
            return;
        }
        if let Some(ctx) = self
            .ai_panel
            .catalog
            .contexts
            .iter()
            .find(|c| c.id == context_id)
            .cloned()
        {
            let agent = self.ai_panel.selected_agent;
            self.launch_context_agent(&ctx, None, Some(agent), window, cx);
        } else {
            self.select_ai_context(Some(context_id), window, cx);
        }
    }

    pub fn launch_skill(
        &mut self,
        skill: &DiscoveredSkill,
        mode: TriggerMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent = self.ai_panel.selected_agent;
        self.launch_skill_with_agent(skill, agent, mode, window, cx);
    }

    pub fn launch_skill_with_agent(
        &mut self,
        skill: &DiscoveredSkill,
        agent: AgentProfile,
        mode: TriggerMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (roots, _) = cx.global::<AppState>().effective_ai_roots();
        let fallback_cwd = self
            .visible_current_tab(cx)
            .map(|t| t.read(cx).current_directory())
            .unwrap_or_else(home_dir);
        let context = resolve_skill_target_context(
            self.ai_panel.active_context(),
            skill,
            &self.ai_panel.catalog,
            &roots,
            fallback_cwd,
        );
        let changed_ctx = self.ai_panel.selected_context_id.as_deref() != Some(context.id.as_str());
        self.ai_panel.selected_context_id = Some(context.id.clone());

        let active_cwd = self
            .visible_current_tab(cx)
            .filter(|t| t.read(cx).ai_context_id.as_deref() == Some(context.id.as_str()))
            .map(|t| t.read(cx).current_directory());
        let target_cwd = active_cwd.as_deref().unwrap_or(context.path.as_path());
        let spec: LaunchSpec = build_launch_spec(&context, Some(target_cwd), skill, agent, mode);

        if let Some(tab) = self.visible_current_tab(cx).cloned()
            && tab
                .read(cx)
                .can_reuse_for_ai_launch(&spec.context_id, &spec.cwd)
        {
            let draft = spec.draft;
            tab.update(cx, |t, cx| {
                t.context_title = Some(spec.title.clone());
                t.ai_osc_title = None;
                t.hook_prompt_title = None;
                t.custom_color = Some(spec.color);
                t.agent_profile = Some(agent);
                t.recompute_titles(cx);
                t.inject_ai_command(&spec.command, spec.submit, draft, cx);
            });
            self.sync_all_context_tabs_to_workspace_history(cx);
            self.focus_active_terminal(window, cx);
            self.update_window_title(window, cx);
            if changed_ctx && self.should_scan_skills(cx) {
                self.start_ai_skills_scan(cx);
            }
            cx.notify();
            return;
        }

        let cwd_str = spec.cwd.to_string_lossy().into_owned();
        self.open_ai_context_tab_with_init(
            AiContextTabInit {
                context_id: spec.context_id,
                title: Some(spec.title),
                color: Some(spec.color),
                command: Some(spec.command),
                submit: spec.submit,
                draft: spec.draft,
                workspace_session_id: None,
                agent_profile: Some(agent),
                agent_session_id: None,
                subtopic: None,
                pinned: false,
                custom_title: None,
            },
            &cwd_str,
            window,
            cx,
        );
        if changed_ctx && self.should_scan_skills(cx) {
            self.start_ai_skills_scan(cx);
        }
    }

    pub fn set_context_color(
        &mut self,
        context_id: &str,
        color: Option<CustomColor>,
        cx: &mut Context<Self>,
    ) {
        {
            let cfg = &mut cx.global_mut::<AppState>().ai_context_config;
            if let Some(c) = color {
                cfg.context_colors
                    .insert(context_id.to_string(), c.as_str().to_string());
            } else {
                cfg.context_colors.remove(context_id);
            }
            cfg.save();
        }
        if let Some(ctx) = self
            .ai_panel
            .catalog
            .contexts
            .iter_mut()
            .find(|c| c.id == context_id)
        {
            ctx.color = color.unwrap_or_else(|| deterministic_color(&ctx.name));
        }
        cx.notify();
    }

    pub fn reorder_context(
        &mut self,
        context_id: &str,
        op: ContextOrderOp,
        cx: &mut Context<Self>,
    ) {
        let current_ids: Vec<String> = self
            .ai_panel
            .catalog
            .contexts
            .iter()
            .map(|c| c.id.clone())
            .collect();
        let siblings = cx
            .global::<AppState>()
            .ai_context_config
            .sibling_ids(&current_ids, context_id);
        let next_order = reorder_among_siblings(&current_ids, &siblings, context_id, op);
        {
            let cfg = &mut cx.global_mut::<AppState>().ai_context_config;
            cfg.context_order = next_order;
            cfg.save();
            apply_context_preferences(&mut self.ai_panel.catalog, cfg);
        }
        cx.notify();
    }

    pub fn reset_context_customization(&mut self, context_id: &str, cx: &mut Context<Self>) {
        {
            let cfg = &mut cx.global_mut::<AppState>().ai_context_config;
            cfg.context_colors.remove(context_id);
            cfg.context_order.retain(|id| id != context_id);
            cfg.set_context_alias(context_id, None);
            cfg.save();
        }
        self.start_ai_catalog_scan(cx);
        crate::app_state::notify_all_windows_ai_contexts(cx);
    }

    pub fn close_all_tabs_in_context(
        &mut self,
        context_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(idx, t)| {
                (t.read(cx).ai_context_id.as_deref() == Some(context_id)).then_some(idx)
            })
            .collect();
        for idx in indices.into_iter().rev() {
            self.request_close_tab(idx, window, cx);
        }
    }

    pub fn reveal_path_in_file_manager(&self, path: &Path) {
        #[cfg(target_os = "macos")]
        {
            let mut cmd = std::process::Command::new("open");
            if path.is_file() {
                cmd.arg("-R").arg(path);
            } else {
                cmd.arg(path);
            }
            let _ = cmd.spawn();
        }
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open")
            .arg(if path.is_file() {
                path.parent().unwrap_or(path)
            } else {
                path
            })
            .spawn();
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("explorer")
            .arg(if path.is_file() {
                path.parent().unwrap_or(path)
            } else {
                path
            })
            .spawn();
    }

    pub fn copy_text_to_clipboard(
        &mut self,
        text: String,
        notice: Option<String>,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if let Some(msg) = notice {
            self.ai_panel.notice = Some(msg);
        }
        cx.notify();
    }

    pub fn launch_context_agent(
        &mut self,
        context: &DiscoveredContext,
        sub_cwd: Option<&Path>,
        agent: Option<AgentProfile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.launch_context_agent_with_subtopic(context, sub_cwd, agent, None, window, cx);
    }

    pub fn launch_context_agent_with_subtopic(
        &mut self,
        context: &DiscoveredContext,
        sub_cwd: Option<&Path>,
        agent: Option<AgentProfile>,
        subtopic: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ai_panel.selected_context_id = Some(context.id.clone());
        let clean_subtopic = normalize_subtopic(subtopic.as_deref());
        if let Some(topic) = clean_subtopic.as_deref() {
            self.ai_panel
                .collapsed_subtopics
                .remove(&subtopic_collapse_key(&context.id, topic));
        }
        let target = sub_cwd.unwrap_or(context.path.as_path());
        let cwd_str = target.to_string_lossy().into_owned();
        let title = if let Some(sub) = sub_cwd {
            let sub_name = sub
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&context.name);
            format!("{}: {}", context.name, sub_name)
        } else {
            context.name.clone()
        };
        let cmd = agent.map(build_agent_bare_command);
        self.open_ai_context_tab_with_init(
            AiContextTabInit {
                context_id: context.id.clone(),
                title: Some(title),
                color: Some(context.color),
                command: cmd,
                submit: true,
                draft: None,
                workspace_session_id: None,
                agent_profile: agent,
                agent_session_id: None,
                subtopic: clean_subtopic,
                pinned: false,
                custom_title: None,
            },
            &cwd_str,
            window,
            cx,
        );
        if self.should_scan_skills(cx) {
            self.start_ai_skills_scan(cx);
        }
    }

    pub fn open_or_scaffold_context_doc(
        &mut self,
        context: &DiscoveredContext,
        kind: ContextFileKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let context_path = context.path.clone();
        let context_name = context.name.clone();
        let res = match read_context_file(&context_path, kind) {
            Ok(content) => Ok((context_path.join(kind.filename()), content)),
            Err(_) => scaffold_or_write_context_file(&context_path, &context_name, kind, None),
        };
        match res {
            Ok((file_path, content)) => {
                let _ = window;
                self.ai_panel.doc_drawer = Some(DocDrawerState {
                    context_name,
                    kind,
                    file_path,
                    content,
                });
                self.start_ai_catalog_scan(cx);
                cx.notify();
            }
            Err(err) => {
                self.ai_panel.notice = Some(err);
                cx.notify();
            }
        }
    }

    pub fn open_new_context_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ai_panel.add_menu = None;
        self.ai_panel.roots_popover_open = false;
        self.ai_panel.skill_launcher = None;
        self.ai_panel.doc_drawer = None;
        self.ai_panel.name_prompt = None;
        let weak = cx.weak_entity();
        let scheme = &self.scheme;
        let name_input = cx.new(|cx| {
            let mut input = TextInput::new("New-Project-Hub", cx);
            apply_input_scheme(&mut input, scheme);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(m) = &mut this.ai_panel.new_context_modal {
                                m.name = text.clone();
                            }
                            this.revalidate_new_context_modal(&text, cx);
                        });
                    }
                })
                .on_submit({
                    let weak = weak.clone();
                    move |text, _, window, cx| {
                        let text = text.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(m) = &mut this.ai_panel.new_context_modal {
                                m.name = text;
                            }
                            this.submit_new_context_modal(window, cx);
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.ai_panel.new_context_modal = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
        });
        let focus = name_input.read(cx).focus_handle.clone();
        self.ai_panel.new_context_modal = Some(NewContextModalState {
            root_index: 0,
            name_input,
            name: String::new(),
            init_git: true,
            create_agents_md: true,
            create_context_md: false,
            error: Some("Name must be between 2 and 64 characters.".to_string()),
        });
        focus.focus(window, cx);
        cx.notify();
    }

    fn revalidate_new_context_modal(&mut self, raw_name: &str, cx: &mut Context<Self>) {
        let roots = scan_roots(&cx.global::<AppState>().effective_ai_roots().0);
        let Some(modal) = &mut self.ai_panel.new_context_modal else {
            return;
        };
        let Some(root) = roots.get(modal.root_index) else {
            modal.error = Some("No enabled Context Root selected.".to_string());
            cx.notify();
            return;
        };
        modal.error = validate_context_name(Path::new(&root.path), raw_name).err();
        cx.notify();
    }

    pub fn submit_new_context_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let roots = scan_roots(&cx.global::<AppState>().effective_ai_roots().0);
        let Some(modal) = self.ai_panel.new_context_modal.as_ref() else {
            return;
        };
        let Some(root) = roots.get(modal.root_index).cloned() else {
            return;
        };
        let name = modal.name.clone();
        if let Err(err) = validate_context_name(Path::new(&root.path), &name) {
            if let Some(m) = &mut self.ai_panel.new_context_modal {
                m.error = Some(err);
            }
            cx.notify();
            return;
        }
        let req = CreateContextRequest {
            root_path: PathBuf::from(&root.path),
            name: name.trim().to_string(),
            init_git: modal.init_git,
            create_agents_md: modal.create_agents_md,
            create_context_md: modal.create_context_md,
        };
        self.ai_panel.new_context_modal = None;
        cx.notify();

        let window_handle = window.window_handle();
        cx.spawn(async move |weak, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { create_context(&req) })
                .await;
            let _ = window_handle.update(cx, |_, window, cx| {
                let _ = weak.update(cx, |this, cx| match res {
                    Ok(created_path) => {
                        let folder_name = created_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("Context")
                            .to_string();
                        this.ai_panel.pending_cli_context = Some(folder_name);
                        this.start_ai_catalog_scan(cx);
                        this.launch_ai_context_by_path(&created_path, window, cx);
                    }
                    Err(err) => {
                        this.ai_panel.notice = Some(err);
                        cx.notify();
                    }
                });
            });
        })
        .detach();
    }

    pub fn update_context_config(
        &mut self,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut ContextConfig),
    ) {
        let cfg = &mut cx.global_mut::<AppState>().ai_context_config;
        mutate(cfg);
        cfg.save();
        self.refresh_context_preferences(cx);
        crate::app_state::notify_all_windows_ai_preferences(cx);
    }

    pub fn refresh_context_preferences(&mut self, cx: &mut Context<Self>) {
        apply_context_preferences(
            &mut self.ai_panel.catalog,
            &cx.global::<AppState>().ai_context_config,
        );
        cx.notify();
    }

    fn catalog_ids(&self) -> Vec<String> {
        self.ai_panel
            .catalog
            .contexts
            .iter()
            .map(|c| c.id.clone())
            .collect()
    }

    pub fn hide_context(&mut self, context_id: &str, cx: &mut Context<Self>) {
        if self.ai_panel.selected_context_id.as_deref() == Some(context_id) {
            self.ai_panel.selected_context_id = None;
        }
        self.update_context_config(cx, |cfg| cfg.set_context_hidden(context_id, true));
    }

    pub fn drop_context(&mut self, dragged: &str, target: DropTarget, cx: &mut Context<Self>) {
        let ids = self.catalog_ids();
        self.update_context_config(cx, |cfg| {
            cfg.drop_context(&ids, dragged, target);
        });
    }

    pub fn remove_folder_root(&mut self, path: &Path, cx: &mut Context<Self>) {
        let cfg = &mut cx.global_mut::<AppState>().ai_context_config;
        let Some(index) = cfg.folder_root_index_for(path) else {
            return;
        };
        cfg.remove_root(index);
        cfg.save();
        self.on_ai_contexts_updated(cx);
        crate::app_state::notify_all_windows_ai_contexts(cx);
        cx.notify();
    }

    pub fn open_name_prompt(
        &mut self,
        kind: NamePromptKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = match &kind {
            NamePromptKind::RenameContext(id) => self
                .ai_panel
                .catalog
                .contexts
                .iter()
                .find(|c| &c.id == id)
                .map(|c| c.name.clone()),
            NamePromptKind::RenameGroup(gid) => cx
                .global::<AppState>()
                .ai_context_config
                .context_groups
                .iter()
                .find(|g| &g.id == gid)
                .map(|g| g.name.clone()),
            NamePromptKind::NewGroup { .. } => None,
        }
        .unwrap_or_default();
        self.ai_panel.add_menu = None;
        self.ai_panel.roots_popover_open = false;
        self.ai_panel.skill_launcher = None;
        self.ai_panel.doc_drawer = None;
        self.ai_panel.new_context_modal = None;

        let weak = cx.weak_entity();
        let scheme = &self.scheme;
        let placeholder = match &kind {
            NamePromptKind::RenameContext(_) => "",
            _ => tr("Group name"),
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new(placeholder, cx);
            apply_input_scheme(&mut input, scheme);
            input.set_text(initial.clone(), cx);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.to_string();
                        let _ = weak.update(cx, |this, _| {
                            if let Some(prompt) = &mut this.ai_panel.name_prompt {
                                prompt.name = text;
                            }
                        });
                    }
                })
                .on_submit({
                    let weak = weak.clone();
                    move |text, _, window, cx| {
                        let text = text.to_string();
                        let weak = weak.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if let Some(prompt) = &mut this.ai_panel.name_prompt {
                                    prompt.name = text;
                                }
                                this.submit_name_prompt(window, cx);
                            });
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.close_name_prompt(window, cx);
                        });
                    }
                })
        });
        let focus = input.read(cx).focus_handle.clone();
        self.ai_panel.name_prompt = Some(NamePromptState {
            kind,
            input,
            name: initial,
        });
        focus.focus(window, cx);
        cx.notify();
    }

    fn close_name_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ai_panel.name_prompt = None;
        self.focus_active_terminal(window, cx);
        cx.notify();
    }

    fn submit_name_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self
            .ai_panel
            .name_prompt
            .as_ref()
            .map(|p| p.name.trim().to_string())
            .filter(|n| !n.is_empty())
        else {
            return;
        };
        let Some(prompt) = self.ai_panel.name_prompt.take() else {
            return;
        };
        match prompt.kind {
            NamePromptKind::RenameContext(id) => {
                let unchanged = self
                    .ai_panel
                    .catalog
                    .contexts
                    .iter()
                    .any(|c| c.id == id && c.name == name);
                if !unchanged {
                    self.update_context_config(cx, |cfg| cfg.set_context_alias(&id, Some(name)));
                }
            }
            NamePromptKind::NewGroup { assign } => {
                self.update_context_config(cx, |cfg| {
                    let gid = cfg.create_group(&name);
                    if let Some(context_id) = assign {
                        cfg.assign_context_group(&context_id, Some(&gid));
                    }
                });
            }
            NamePromptKind::RenameGroup(gid) => {
                self.update_context_config(cx, |cfg| cfg.rename_group(&gid, &name));
            }
        }
        self.focus_active_terminal(window, cx);
        cx.notify();
    }

    pub fn add_ai_context_root(&mut self, cx: &mut Context<Self>) {
        let raw = self.ai_panel.new_root_text.trim().to_string();
        if raw.is_empty() {
            return;
        }
        let hub_mode = self.ai_panel.new_root_hub_mode;
        if !self.add_root(expand_tilde(&raw), RootKind::Scan, hub_mode, cx) {
            return;
        }
        self.ai_panel.new_root_text.clear();
        let input = self.ai_panel.new_root_input.clone();
        cx.defer(move |cx| {
            input.update(cx, |input, cx| {
                input.set_text("", cx);
            });
        });
        cx.notify();
    }

    pub fn add_ai_root_path(&mut self, path: PathBuf, kind: RootKind, cx: &mut Context<Self>) {
        self.add_root(path, kind, false, cx);
    }

    fn add_root(
        &mut self,
        path: PathBuf,
        kind: RootKind,
        force_hub: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !path.is_dir() {
            self.ai_panel.notice = Some(format!("{}: {}", tr("Folder not found"), path.display()));
            cx.notify();
            return false;
        }
        let cfg = &mut cx.global_mut::<AppState>().ai_context_config;
        let outcome = cfg.add_root_path(&path, kind);
        if force_hub && kind == RootKind::Scan {
            let canonical = std::fs::canonicalize(&path).unwrap_or(path);
            if let Some(root) = cfg.roots.iter_mut().find(|r| {
                std::fs::canonicalize(&r.path).unwrap_or_else(|_| PathBuf::from(&r.path))
                    == canonical
            }) && root.kind == RootKind::Scan
            {
                root.hub_mode = true;
            }
        }
        cfg.save();
        self.ai_panel.notice =
            (outcome == AddRootOutcome::AlreadyPresent).then(|| tr("Already added").to_string());
        self.on_ai_contexts_updated(cx);
        crate::app_state::notify_all_windows_ai_contexts(cx);
        cx.notify();
        true
    }

    pub fn pick_ai_root_folder(
        &mut self,
        kind: RootKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ai_panel.add_menu = None;
        self.focus_active_terminal(window, cx);
        let prompt = match kind {
            RootKind::Scan => tr("Add Context Root"),
            RootKind::Folder => tr("Add Folder"),
        };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picked.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.add_ai_root_path(path, kind, cx);
                    }
                }
                Ok(Err(err)) => {
                    this.ai_panel.notice = Some(err.to_string());
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
        cx.notify();
    }

    pub fn handle_ai_modal_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.ai_panel.skill_launcher.is_some() {
            let key = event.keystroke.key.as_str();
            if key == "escape" {
                cx.stop_propagation();
                self.ai_panel.skill_launcher = None;
                self.focus_active_terminal(window, cx);
                cx.notify();
                return true;
            }
            if key == "tab" {
                cx.stop_propagation();
                let next = self.ai_panel.selected_agent.cycle_skill_agent();
                self.select_ai_agent(next, cx);
                return true;
            }
            let total = self.filtered_launcher_skills().len();
            if key == "down" {
                cx.stop_propagation();
                if total > 0
                    && let Some(launcher) = &mut self.ai_panel.skill_launcher
                {
                    launcher.selected_index = (launcher.selected_index + 1) % total;
                    cx.notify();
                }
                return true;
            }
            if key == "up" {
                cx.stop_propagation();
                if total > 0
                    && let Some(launcher) = &mut self.ai_panel.skill_launcher
                {
                    launcher.selected_index = if launcher.selected_index == 0 {
                        total - 1
                    } else {
                        launcher.selected_index - 1
                    };
                    cx.notify();
                }
                return true;
            }
            if key == "enter" {
                cx.stop_propagation();
                self.launch_selected_launcher_skill(event.keystroke.modifiers.shift, window, cx);
                return true;
            }
        }

        if event.keystroke.key == "escape" {
            if self.ai_panel.name_prompt.is_some() {
                self.close_name_prompt(window, cx);
                return true;
            }
            if self.ai_panel.doc_drawer.is_some() {
                self.ai_panel.doc_drawer = None;
                self.focus_active_terminal(window, cx);
                cx.notify();
                return true;
            }
            if self.ai_panel.new_context_modal.is_some() {
                self.ai_panel.new_context_modal = None;
                self.focus_active_terminal(window, cx);
                cx.notify();
                return true;
            }
            if self.ai_panel.add_menu.is_some() {
                self.ai_panel.add_menu = None;
                self.focus_active_terminal(window, cx);
                cx.notify();
                return true;
            }
            if self.ai_panel.roots_popover_open {
                self.ai_panel.roots_popover_open = false;
                self.focus_active_terminal(window, cx);
                cx.notify();
                return true;
            }
        }
        false
    }

    pub fn render_ai_sidebar(
        &self,
        window_width: f32,
        window_height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let effective_w = if window_width < 440.0 {
            200.0
        } else {
            self.ai_panel
                .sidebar_width
                .clamp(200.0, (window_width - 260.0).max(200.0))
        };
        let active_tab_id = self.visible_current_tab(cx).map(|t| t.read(cx).id);
        let (show_footer, show_skills) = {
            let s = &cx.global::<AppState>().settings;
            (s.show_agent_footer, s.show_skills_sidebar)
        };
        let skills_open = self.ai_panel.skills_section_open;
        let mut sessions_h = self.ai_panel.sessions_height.clamp(120.0, 560.0);
        let mut skills_h = if show_skills && skills_open {
            self.ai_panel.skills_height.clamp(110.0, 460.0)
        } else {
            0.0
        };
        // Reserve space for headerbar, sidebar top controls, resize handles,
        // optional collapsed skills header, and >=120px for the Contexts list.
        let fixed_chrome_h = 42.0
            + 125.0
            + 10.0
            + if show_skills && !skills_open {
                28.0
            } else {
                0.0
            };
        let min_contexts_h = 120.0;
        let max_combined_h = (window_height - fixed_chrome_h - min_contexts_h).max(120.0);
        if show_skills && skills_open {
            let max_skills_h = (max_combined_h - 120.0).max(110.0);
            skills_h = skills_h.min(max_skills_h);
            let max_sessions_h = (max_combined_h - skills_h).max(120.0);
            sessions_h = sessions_h.min(max_sessions_h);
        } else {
            sessions_h = sessions_h.min(max_combined_h);
        }
        let bg = self.scheme.overview_bg.to_hsla();
        let card_bg = self.scheme.background.to_hsla();
        let fg = self.scheme.foreground.to_hsla();
        let muted = fg.opacity(0.58);
        let border = fg.opacity(0.12);
        let accent = self.scheme.remote;
        let accent_hsla = accent.to_hsla();
        let done_col = self.scheme.custom_color(CustomColor::Green).0.to_hsla();
        let working_col = self.scheme.custom_color(CustomColor::Blue).0.to_hsla();
        let waiting_col = self.scheme.custom_color(CustomColor::Yellow).0.to_hsla();
        let error_col = self.scheme.custom_color(CustomColor::Red).0.to_hsla();

        let search_query = &self.ai_panel.search_query;
        let q_lower = search_query.trim().to_ascii_lowercase();
        let filtered_contexts = filter_contexts(&self.ai_panel.catalog.contexts, search_query);
        let selected_id = self.ai_panel.selected_context_id.as_deref();
        let selected_agent = self.ai_panel.selected_agent;
        let active_sessions_tab = self.ai_panel.sessions_tab;
        let now = now_ms();

        let active_filter_ctx: Option<DiscoveredContext> = selected_id.and_then(|cid| {
            self.ai_panel
                .catalog
                .contexts
                .iter()
                .find(|c| c.id == cid)
                .cloned()
        });
        let show_ctx_badge = active_filter_ctx.is_none();

        let all_sessions: Vec<SidebarSessionItem> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(tab_idx, entity)| {
                let tab = entity.read(cx);
                let ctx_id_clean = tab.ai_context_id.clone().filter(|s| !s.trim().is_empty());
                let ctx_meta = ctx_id_clean.as_deref().and_then(|cid| {
                    self.ai_panel
                        .catalog
                        .contexts
                        .iter()
                        .find(|c| c.id == cid)
                        .map(|c| (c.name.clone(), c.color))
                });
                let color = tab
                    .custom_color
                    .or_else(|| ctx_meta.as_ref().map(|(_, c)| *c))
                    .unwrap_or(CustomColor::Blue);
                SidebarSessionItem {
                    tab_idx,
                    tab_id: tab.id,
                    workspace_session_id: tab.workspace_session_id.clone(),
                    title: tab.title.clone(),
                    color,
                    pinned: tab.pinned,
                    subtopic: tab.subtopic.clone(),
                    agent_profile: tab.agent_profile,
                    context_pct: tab.context_pct().filter(|_| show_footer),
                    activity: self.tab_aggregated_activity(entity, cx),
                    pane_count: self.pane_count_for_tab(tab.id),
                    last_active_at_ms: tab.last_active_at_ms,
                    context_id: ctx_id_clean,
                    context_name: ctx_meta.map(|(n, _)| n),
                }
            })
            .collect();

        let live_ws_ids: HashSet<String> = all_sessions
            .iter()
            .filter_map(|s| s.workspace_session_id.clone())
            .collect();
        let dormant_sessions: Vec<WorkspaceSessionRecord> = cx
            .global::<AppState>()
            .workspace_sessions
            .sessions
            .iter()
            .filter(|rec| !live_ws_ids.contains(&rec.id))
            .cloned()
            .collect();

        let working_total = all_sessions
            .iter()
            .filter(|s| s.activity == AgentActivity::Working)
            .count();
        let waiting_total = all_sessions
            .iter()
            .filter(|s| s.activity == AgentActivity::Waiting)
            .count();
        let done_total = all_sessions
            .iter()
            .filter(|s| s.activity == AgentActivity::Done)
            .count();
        let error_total = all_sessions
            .iter()
            .filter(|s| s.activity == AgentActivity::Error)
            .count();

        let pinned_activity_dot: Option<gpui::Hsla> = if all_sessions
            .iter()
            .any(|s| s.pinned && s.activity == AgentActivity::Working)
        {
            Some(working_col)
        } else if all_sessions
            .iter()
            .any(|s| s.pinned && s.activity == AgentActivity::Waiting)
        {
            Some(waiting_col)
        } else {
            None
        };

        let contexts_by_id: HashMap<&str, &DiscoveredContext> = filtered_contexts
            .iter()
            .map(|c| (c.id.as_str(), *c))
            .collect();
        let catalog_index: HashMap<&str, usize> = self
            .ai_panel
            .catalog
            .contexts
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.as_str(), i))
            .collect();
        let filtered_ids: Vec<String> = filtered_contexts.iter().map(|c| c.id.clone()).collect();
        let rows = sidebar_rows(
            &filtered_ids,
            &cx.global::<AppState>().ai_context_config,
            !q_lower.is_empty(),
        );

        let ctx_name_by_id: std::collections::HashMap<&str, &str> = self
            .ai_panel
            .catalog
            .contexts
            .iter()
            .map(|c| (c.id.as_str(), c.name.as_str()))
            .collect();

        let matches_ctx = |cid: Option<&str>| -> bool {
            match active_filter_ctx.as_ref() {
                Some(ctx) => cid == Some(ctx.id.as_str()),
                None => true,
            }
        };
        let matches_q_live = |s: &SidebarSessionItem| -> bool {
            q_lower.is_empty()
                || matches_session_query(&s.title, s.subtopic.as_deref(), s.agent_profile, &q_lower)
                || s.context_name
                    .as_deref()
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&q_lower))
        };
        let matches_q_dormant = |r: &WorkspaceSessionRecord| -> bool {
            if q_lower.is_empty() {
                return true;
            }
            let cname = (!r.context_id.trim().is_empty())
                .then(|| ctx_name_by_id.get(r.context_id.as_str()).copied())
                .flatten();
            matches_session_query(
                r.display_title(),
                r.subtopic.as_deref(),
                r.agent_profile,
                &q_lower,
            ) || cname.is_some_and(|n| n.to_ascii_lowercase().contains(&q_lower))
        };

        let mut open_live: Vec<SidebarSessionItem> = all_sessions
            .iter()
            .filter(|s| !s.pinned && matches_ctx(s.context_id.as_deref()) && matches_q_live(s))
            .cloned()
            .collect();
        open_live.sort_by_key(|s| {
            (
                activity_sort_rank(s.activity),
                std::cmp::Reverse(s.last_active_at_ms),
            )
        });

        let mut pinned_live: Vec<SidebarSessionItem> = all_sessions
            .iter()
            .filter(|s| s.pinned && matches_ctx(s.context_id.as_deref()) && matches_q_live(s))
            .cloned()
            .collect();
        pinned_live.sort_by_key(|s| {
            (
                activity_sort_rank(s.activity),
                std::cmp::Reverse(s.last_active_at_ms),
            )
        });

        let mut open_dormant: Vec<WorkspaceSessionRecord> = Vec::new();
        let mut pinned_dormant: Vec<WorkspaceSessionRecord> = Vec::new();
        let mut history_dormant: Vec<WorkspaceSessionRecord> = Vec::new();
        for rec in &dormant_sessions {
            let cid = (!rec.context_id.trim().is_empty()).then_some(rec.context_id.as_str());
            if !matches_ctx(cid) || !matches_q_dormant(rec) {
                continue;
            }
            match classify_dormant_record(rec, now) {
                SessionBucket::Open => open_dormant.push(rec.clone()),
                SessionBucket::Pinned => pinned_dormant.push(rec.clone()),
                SessionBucket::History => history_dormant.push(rec.clone()),
            }
        }
        open_dormant.sort_by_key(|r| std::cmp::Reverse(r.last_active_at_ms));
        pinned_dormant.sort_by_key(|r| std::cmp::Reverse(r.last_active_at_ms));
        history_dormant.sort_by_key(|r| std::cmp::Reverse(r.last_active_at_ms));

        let open_count = open_live.len() + open_dormant.len();
        let pinned_count = pinned_live.len() + pinned_dormant.len();
        let history_count = history_dormant.len();

        let (filtered_skill_count, skill_groups): (
            usize,
            Vec<(SkillScope, String, Vec<DiscoveredSkill>)>,
        ) = if show_skills {
            let filtered_skills = filter_skills(&self.ai_panel.skills, search_query);
            let active_ctx_name = self.ai_panel.active_context().map(|c| c.name.clone());
            let groups = [
                (
                    SkillScope::Hub,
                    active_ctx_name
                        .as_deref()
                        .map(|n| format!("Projeto · {n}"))
                        .unwrap_or_else(|| "Projeto / Hub".to_string()),
                ),
                (SkillScope::SharedHub, "Shared-Hub".to_string()),
                (SkillScope::Global, "Globais".to_string()),
            ]
            .into_iter()
            .filter_map(|(scope, label)| {
                let items: Vec<DiscoveredSkill> = filtered_skills
                    .iter()
                    .filter(|s| s.scope == scope)
                    .take(40)
                    .map(|s| (*s).clone())
                    .collect();
                (!items.is_empty()).then_some((scope, label, items))
            })
            .collect();
            (filtered_skills.len(), groups)
        } else {
            (0, Vec::new())
        };

        div()
            .id("ai-contexts-sidebar")
            .w(px(effective_w))
            .flex_shrink_0()
            .h_full()
            .bg(bg)
            .flex()
            .flex_col()
            .child(
                div()
                    .p_2p5()
                    .border_b_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(muted)
                                            .child("AGENT DECK"),
                                    )
                                    .when(working_total > 0, |d| {
                                        d.child(
                                            div()
                                                .px_1()
                                                .rounded_sm()
                                                .bg(working_col.opacity(0.20))
                                                .text_size(px(9.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("● {working_total}")),
                                        )
                                    })
                                    .when(waiting_total > 0, |d| {
                                        d.child(
                                            div()
                                                .px_1()
                                                .rounded_sm()
                                                .bg(waiting_col.opacity(0.22))
                                                .text_size(px(9.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("● {waiting_total}")),
                                        )
                                    })
                                    .when(done_total > 0, |d| {
                                        d.child(
                                            div()
                                                .px_1()
                                                .rounded_sm()
                                                .bg(done_col.opacity(0.22))
                                                .text_size(px(9.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("● {done_total}")),
                                        )
                                    })
                                    .when(error_total > 0, |d| {
                                        d.child(
                                            div()
                                                .px_1()
                                                .rounded_sm()
                                                .bg(error_col.opacity(0.24))
                                                .text_size(px(9.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("● {error_total}")),
                                        )
                                    }),
                            )
                            .child(
                                div().flex().items_center().gap_1().child(
                                    div()
                                        .id("sidebar-add-btn")
                                        .debug_selector(|| "sidebar-add-btn".to_string())
                                        .w(px(24.0))
                                        .h(px(22.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(fg.opacity(0.08))
                                        .hover(|s| s.bg(fg.opacity(0.16)))
                                        .child(
                                            svg()
                                                .path("icons/plus.svg")
                                                .size(px(12.0))
                                                .text_color(fg),
                                        )
                                        .on_click(cx.listener(
                                            |this, event: &gpui::ClickEvent, window, cx| {
                                                this.ai_panel.roots_popover_open = false;
                                                this.ai_panel.add_menu = Some(event.position());
                                                this.ai_panel.add_menu_focus.focus(window, cx);
                                                cx.notify();
                                            },
                                        )),
                                ).child(
                                    div()
                                        .id("sidebar-rescan-btn")
                                        .w(px(24.0))
                                        .h(px(22.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(fg.opacity(0.08))
                                        .hover(|s| s.bg(fg.opacity(0.16)))
                                        .text_xs()
                                        .text_color(fg)
                                        .child(if self.ai_panel.is_scanning {
                                            "...".into_any_element()
                                        } else {
                                            svg()
                                                .path("icons/refresh.svg")
                                                .size(px(12.0))
                                                .text_color(fg)
                                                .into_any_element()
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.start_ai_catalog_scan(cx);
                                        })),
                                ),
                            ),
                    )
                    .child(
                        {
                            let default_agent = cx.global::<AppState>().effective_agent_profile();
                            div()
                                .p_0p5()
                                .rounded_md()
                                .bg(fg.opacity(0.06))
                                .flex()
                                .items_center()
                                .gap_1()
                                .children(AgentProfile::PRIMARY_SKILL_AGENTS.iter().map(|agent| {
                                    let agent = *agent;
                                    let active = selected_agent == agent;
                                    let is_default = default_agent == agent;
                                    let installed =
                                        self.ai_panel.available_agents.is_available(agent);
                                    div()
                                        .id(SharedString::from(format!(
                                            "sidebar-agent-{}",
                                            agent.id()
                                        )))
                                        .debug_selector(move || {
                                            format!("sidebar-agent-{}", agent.id())
                                        })
                                        .flex_1()
                                        .py_0p5()
                                        .px_1()
                                        .rounded_sm()
                                        .cursor_pointer()
                                        .bg(chip_bg(fg, active, accent))
                                        .hover(|s| s.bg(fg.opacity(0.18)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap_0p5()
                                        .text_size(px(10.0))
                                        .font_weight(if active {
                                            gpui::FontWeight::BOLD
                                        } else {
                                            gpui::FontWeight::MEDIUM
                                        })
                                        .text_color(if installed || active { fg } else { muted })
                                        .child(agent.label())
                                        .when(is_default, |d| {
                                            d.child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "sidebar-agent-default-{}",
                                                        agent.id()
                                                    )))
                                                    .debug_selector(move || {
                                                        format!(
                                                            "sidebar-agent-default-{}",
                                                            agent.id()
                                                        )
                                                    })
                                                    .text_size(px(8.5))
                                                    .text_color(waiting_col)
                                                    .child("★"),
                                            )
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.select_ai_agent(agent, cx);
                                        }))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                                    if ev.click_count >= 2 {
                                                        cx.stop_propagation();
                                                        this.set_default_ai_agent(agent, cx);
                                                    }
                                                },
                                            ),
                                        )
                                }))
                        },
                    )
                    .child(self.ai_panel.context_search.clone())
                    .when_some(self.ai_panel.notice.as_ref(), |d, note| {
                        d.child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(self.scheme.admin.to_hsla().opacity(0.22))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .text_color(fg)
                                        .truncate()
                                        .child(note.clone()),
                                )
                                .child(
                                    div()
                                        .id("dismiss-ai-notice")
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(muted)
                                        .child("×")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.ai_panel.notice = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                    }),
            )
            // Top Sessions Area (Segmented Open / Pinned / History)
            .child(
                div()
                    .id("sidebar-sessions-area")
                    .h(px(sessions_h))
                    .flex_shrink_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_1p5()
                            .py_1()
                            .border_b_1()
                            .border_color(border)
                            .bg(fg.opacity(0.02))
                            .flex()
                            .items_center()
                            .gap_1()
                            .child({
                                let active = active_sessions_tab == SidebarSessionsTab::Open;
                                div()
                                    .id("sidebar-tab-open")
                                    .debug_selector(|| "sidebar-tab-open".into())
                                    .flex_1()
                                    .min_w_0()
                                    .py_0p5()
                                    .px_1()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(if active {
                                        accent_hsla.opacity(0.24)
                                    } else {
                                        fg.opacity(0.04)
                                    })
                                    .hover(|s| s.bg(fg.opacity(0.12)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .text_size(px(10.0))
                                    .font_weight(if active {
                                        gpui::FontWeight::BOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if active { fg } else { muted })
                                    .child(
                                        div()
                                            .min_w_0()
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(format!("Open ({open_count})")),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ai_panel.sessions_tab = SidebarSessionsTab::Open;
                                        cx.notify();
                                    }))
                            })
                            .child({
                                let active = active_sessions_tab == SidebarSessionsTab::Pinned;
                                div()
                                    .id("sidebar-tab-pinned")
                                    .debug_selector(|| "sidebar-tab-pinned".into())
                                    .flex_1()
                                    .min_w_0()
                                    .py_0p5()
                                    .px_1()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(if active {
                                        accent_hsla.opacity(0.24)
                                    } else {
                                        fg.opacity(0.04)
                                    })
                                    .hover(|s| s.bg(fg.opacity(0.12)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .text_size(px(10.0))
                                    .font_weight(if active {
                                        gpui::FontWeight::BOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if active { fg } else { muted })
                                    .when_some(pinned_activity_dot, |d, dot| {
                                        d.child(
                                            div()
                                                .debug_selector(|| {
                                                    "sidebar-tab-pinned-activity-dot".into()
                                                })
                                                .w(px(5.0))
                                                .h(px(5.0))
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(dot),
                                        )
                                    })
                                    .child(
                                        div()
                                            .min_w_0()
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(format!("Pinned ({pinned_count})")),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ai_panel.sessions_tab = SidebarSessionsTab::Pinned;
                                        cx.notify();
                                    }))
                            })
                            .child({
                                let active = active_sessions_tab == SidebarSessionsTab::History;
                                div()
                                    .id("sidebar-tab-history")
                                    .debug_selector(|| "sidebar-tab-history".into())
                                    .flex_1()
                                    .min_w_0()
                                    .py_0p5()
                                    .px_1()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(if active {
                                        accent_hsla.opacity(0.24)
                                    } else {
                                        fg.opacity(0.04)
                                    })
                                    .hover(|s| s.bg(fg.opacity(0.12)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .text_size(px(10.0))
                                    .font_weight(if active {
                                        gpui::FontWeight::BOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if active { fg } else { muted })
                                    .child(
                                        div()
                                            .min_w_0()
                                            .whitespace_nowrap()
                                            .truncate()
                                            .child(format!("History ({history_count})")),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ai_panel.sessions_tab = SidebarSessionsTab::History;
                                        cx.notify();
                                    }))
                            }),
                    )
                    .when_some(active_filter_ctx.clone(), |d, fctx| {
                        let swatch = self.scheme.custom_color(fctx.color).0.to_hsla();
                        d.child(
                            div()
                                .px_1p5()
                                .pt_1()
                                .flex()
                                .items_center()
                                .child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(swatch.opacity(0.18))
                                        .border_1()
                                        .border_color(swatch.opacity(0.45))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .max_w_full()
                                        .child(
                                            div()
                                                .w(px(6.0))
                                                .h(px(6.0))
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(swatch),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(9.5))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .truncate()
                                                .child(fctx.name),
                                        )
                                        .child(
                                            div()
                                                .id("sidebar-clear-context-filter")
                                                .debug_selector(|| {
                                                    "sidebar-clear-context-filter".into()
                                                })
                                                .px_0p5()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(fg.opacity(0.16)))
                                                .text_size(px(10.0))
                                                .text_color(muted)
                                                .child("×")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.select_ai_context(None, window, cx);
                                                })),
                                        ),
                                ),
                        )
                    })
                    .when(
                        active_sessions_tab == SidebarSessionsTab::History && history_count > 0,
                        |d| {
                            d.child(
                                div()
                                    .px_1p5()
                                    .pt_1()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .child(
                                        div()
                                            .id("sidebar-clear-history")
                                            .debug_selector(|| "sidebar-clear-history".into())
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(fg.opacity(0.06))
                                            .hover(|s| s.bg(error_col.opacity(0.22)))
                                            .text_size(px(9.5))
                                            .text_color(muted)
                                            .child("Clear History")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let live_ids =
                                                    this.collect_all_live_workspace_session_ids(cx);
                                                let removed = cx
                                                    .global_mut::<AppState>()
                                                    .workspace_sessions
                                                    .clear_history(now_ms(), &live_ids);
                                                if removed > 0 {
                                                    crate::app_state::notify_all_windows_workspace_sessions(cx);
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                        },
                    )
                    .child(
                        div()
                            .id("sidebar-sessions-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_1p5()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(match active_sessions_tab {
                                SidebarSessionsTab::Open => {
                                    if open_live.is_empty() && open_dormant.is_empty() {
                                        div()
                                            .px_2()
                                            .py_3()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child("No open sessions")
                                            .into_any_element()
                                    } else {
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .children(open_live.into_iter().map(|item| {
                                                self.render_sidebar_session_row(
                                                    item,
                                                    active_tab_id,
                                                    show_ctx_badge,
                                                    done_col,
                                                    working_col,
                                                    waiting_col,
                                                    error_col,
                                                    cx,
                                                )
                                            }))
                                            .children(open_dormant.into_iter().map(|rec| {
                                                self.render_saved_session_row(
                                                    rec,
                                                    waiting_col,
                                                    now,
                                                    show_ctx_badge,
                                                    true,
                                                    cx,
                                                )
                                            }))
                                            .into_any_element()
                                    }
                                }
                                SidebarSessionsTab::Pinned => {
                                    if pinned_live.is_empty() && pinned_dormant.is_empty() {
                                        div()
                                            .px_2()
                                            .py_3()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child("Pin sessions with ☆ to keep them here")
                                            .into_any_element()
                                    } else {
                                        let buckets = group_sessions_by_subtopic(
                                            pinned_live,
                                            pinned_dormant,
                                        );
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .children(buckets.into_iter().map(|bucket| {
                                                if let Some(topic_label) = bucket.label {
                                                    let unique_ctx_id: Option<String> = {
                                                        let mut iter = bucket
                                                            .live
                                                            .iter()
                                                            .filter_map(|s| {
                                                                s.context_id
                                                                    .as_deref()
                                                                    .filter(|c| !c.trim().is_empty())
                                                            })
                                                            .chain(
                                                                bucket
                                                                    .dormant
                                                                    .iter()
                                                                    .map(|r| r.context_id.as_str())
                                                                    .filter(|c| !c.trim().is_empty()),
                                                            );
                                                        match iter.next() {
                                                            Some(first)
                                                                if iter.all(|id| id == first) =>
                                                            {
                                                                Some(first.to_string())
                                                            }
                                                            _ => None,
                                                        }
                                                    };
                                                    let key = subtopic_collapse_key(
                                                        unique_ctx_id
                                                            .as_deref()
                                                            .unwrap_or("__pinned__"),
                                                        &topic_label,
                                                    );
                                                    let key_click = key.clone();
                                                    let slug = subtopic_dom_slug(&topic_label);
                                                    let collapsed = self
                                                        .ai_panel
                                                        .collapsed_subtopics
                                                        .contains(&key);
                                                    let item_count =
                                                        bucket.live.len() + bucket.dormant.len();
                                                    let hdr_id = match unique_ctx_id.as_deref() {
                                                        Some(cid) => {
                                                            format!("subtopic-hdr-{cid}-{slug}")
                                                        }
                                                        None => {
                                                            format!("subtopic-hdr-pinned-{slug}")
                                                        }
                                                    };
                                                    let hdr_dbg = hdr_id.clone();
                                                    let topic_ctx = unique_ctx_id.as_deref().and_then(|cid| {
                                                        self.ai_panel
                                                            .catalog
                                                            .contexts
                                                            .iter()
                                                            .find(|c| c.id == cid)
                                                            .cloned()
                                                    });
                                                    let topic_for_launch = topic_label.clone();
                                                    let plus_id = format!(
                                                        "subtopic-plus-{}-{slug}",
                                                        unique_ctx_id
                                                            .as_deref()
                                                            .unwrap_or("pinned")
                                                    );
                                                    let plus_dbg = plus_id.clone();

                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_0p5()
                                                        .mt_0p5()
                                                        .child(
                                                            div()
                                                                .id(SharedString::from(hdr_id))
                                                                .debug_selector(move || {
                                                                    hdr_dbg.clone()
                                                                })
                                                                .px_1()
                                                                .py_0p5()
                                                                .rounded_sm()
                                                                .cursor_pointer()
                                                                .hover(|s| s.bg(fg.opacity(0.08)))
                                                                .flex()
                                                                .items_center()
                                                                .gap_1()
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        if !this
                                                                            .ai_panel
                                                                            .collapsed_subtopics
                                                                            .remove(&key_click)
                                                                        {
                                                                            this.ai_panel
                                                                                .collapsed_subtopics
                                                                                .insert(
                                                                                    key_click
                                                                                        .clone(),
                                                                                );
                                                                        }
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .child(
                                                                    div()
                                                                        .w(px(9.0))
                                                                        .text_size(px(9.0))
                                                                        .text_color(muted)
                                                                        .child(if collapsed {
                                                                            "▸"
                                                                        } else {
                                                                            "▾"
                                                                        }),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(9.5))
                                                                        .font_weight(
                                                                            gpui::FontWeight::BOLD,
                                                                        )
                                                                        .text_color(
                                                                            accent_hsla
                                                                                .opacity(0.9),
                                                                        )
                                                                        .child("#"),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .flex_1()
                                                                        .min_w_0()
                                                                        .text_size(px(10.0))
                                                                        .font_weight(
                                                                            gpui::FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(fg.opacity(0.84))
                                                                        .truncate()
                                                                        .child(topic_label),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .px_1()
                                                                        .rounded_sm()
                                                                        .bg(fg.opacity(0.08))
                                                                        .text_size(px(8.5))
                                                                        .text_color(muted)
                                                                        .child(format!(
                                                                            "{item_count}"
                                                                        )),
                                                                )
                                                                .when_some(
                                                                    topic_ctx,
                                                                    |d, ctx_topic| {
                                                                        d.child(
                                                                            div()
                                                                                .id(
                                                                                    SharedString::from(
                                                                                        plus_id,
                                                                                    ),
                                                                                )
                                                                                .debug_selector(
                                                                                    move || {
                                                                                        plus_dbg
                                                                                            .clone()
                                                                                    },
                                                                                )
                                                                                .px_1()
                                                                                .rounded_sm()
                                                                                .hover(|s| {
                                                                                    s.bg(fg
                                                                                        .opacity(
                                                                                            0.18,
                                                                                        ))
                                                                                })
                                                                                .text_size(px(10.0))
                                                                                .text_color(muted)
                                                                                .child("+")
                                                                                .on_click(
                                                                                    cx.listener(
                                                                                        move |this,
                                                                                              _,
                                                                                              window,
                                                                                              cx| {
                                                                                            cx.stop_propagation();
                                                                                            let agent = this.ai_panel.selected_agent;
                                                                                            this.launch_context_agent_with_subtopic(
                                                                                                &ctx_topic,
                                                                                                None,
                                                                                                Some(agent),
                                                                                                Some(topic_for_launch.clone()),
                                                                                                window,
                                                                                                cx,
                                                                                            );
                                                                                        },
                                                                                    ),
                                                                                ),
                                                                        )
                                                                    },
                                                                ),
                                                        )
                                                        .when(!collapsed, |sub| {
                                                            sub.child(
                                                                div()
                                                                    .ml_2p5()
                                                                    .pl_1()
                                                                    .border_l_1()
                                                                    .border_color(border)
                                                                    .flex()
                                                                    .flex_col()
                                                                    .gap_0p5()
                                                                    .children(
                                                                        bucket
                                                                            .live
                                                                            .into_iter()
                                                                            .map(|item| {
                                                                                self.render_sidebar_session_row(
                                                                                    item,
                                                                                    active_tab_id,
                                                                                    show_ctx_badge,
                                                                                    done_col,
                                                                                    working_col,
                                                                                    waiting_col,
                                                                                    error_col,
                                                                                    cx,
                                                                                )
                                                                            }),
                                                                    )
                                                                    .children(
                                                                        bucket
                                                                            .dormant
                                                                            .into_iter()
                                                                            .map(|rec| {
                                                                                self.render_saved_session_row(
                                                                                    rec,
                                                                                    waiting_col,
                                                                                    now,
                                                                                    show_ctx_badge,
                                                                                    false,
                                                                                    cx,
                                                                                )
                                                                            }),
                                                                    ),
                                                            )
                                                        })
                                                        .into_any_element()
                                                } else {
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_0p5()
                                                        .children(
                                                            bucket.live.into_iter().map(|item| {
                                                                self.render_sidebar_session_row(
                                                                    item,
                                                                    active_tab_id,
                                                                    show_ctx_badge,
                                                                    done_col,
                                                                    working_col,
                                                                    waiting_col,
                                                                    error_col,
                                                                    cx,
                                                                )
                                                            }),
                                                        )
                                                        .children(
                                                            bucket.dormant.into_iter().map(
                                                                |rec| {
                                                                    self.render_saved_session_row(
                                                                        rec,
                                                                        waiting_col,
                                                                        now,
                                                                        show_ctx_badge,
                                                                        false,
                                                                        cx,
                                                                    )
                                                                },
                                                            ),
                                                        )
                                                        .into_any_element()
                                                }
                                            }))
                                            .into_any_element()
                                    }
                                }
                                SidebarSessionsTab::History => {
                                    if history_dormant.is_empty() {
                                        div()
                                            .px_2()
                                            .py_3()
                                            .text_size(px(10.5))
                                            .text_color(muted)
                                            .child("No archived sessions yet")
                                            .into_any_element()
                                    } else {
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .children(history_dormant.into_iter().map(|rec| {
                                                self.render_saved_session_row(
                                                    rec,
                                                    waiting_col,
                                                    now,
                                                    show_ctx_badge,
                                                    true,
                                                    cx,
                                                )
                                            }))
                                            .into_any_element()
                                    }
                                }
                            }),
                    ),
            )
            // Resizable Horizontal Divider between Sessions and Contexts
            .child(
                div()
                    .id("sidebar-sessions-resize")
                    .debug_selector(|| "sidebar-sessions-resize".into())
                    .h(px(5.0))
                    .w_full()
                    .flex_shrink_0()
                    .cursor(CursorStyle::ResizeUpDown)
                    .border_t_1()
                    .border_b_1()
                    .border_color(border)
                    .hover(|s| s.bg(accent_hsla.opacity(0.45)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.resize_drag = Some(ResizeDrag::SessionsHeight {
                                start_y: f32::from(ev.position.y),
                                start_height: this.ai_panel.sessions_height,
                            });
                            cx.notify();
                        }),
                    ),
            )
            // Bottom Contexts Launcher Area (no nested session rows)
            .child(
                div()
                    .id("sidebar-contexts-area")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .bg(fg.opacity(0.02))
                            .border_b_1()
                            .border_color(border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(10.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(muted)
                                    .child("CONTEXTS"),
                            ),
                    )
                    .child(
                        div()
                            .id("sidebar-contexts-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_1p5()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .children(rows.into_iter().map(|row| {
                        let (ctx, grouped) = match row {
                            SidebarRowSpec::Group {
                                id,
                                name,
                                collapsed,
                                count,
                            } => {
                                let selector = format!("ctx-group-{id}");
                                let toggle_id = id.clone();
                                let dragged = DraggedGroup {
                                    id: id.clone(),
                                    name: name.clone(),
                                };
                                let drop_id = id.clone();
                                let drop_group_id = id.clone();
                                return div()
                                    .id(SharedString::from(selector.clone()))
                                    .border_t_2()
                                    .border_color(gpui::transparent_black())
                                    .on_drag(dragged, move |dragged, offset, _, cx| {
                                        let name = dragged.name.clone();
                                        cx.new(|_| DragLabel {
                                            name,
                                            offset,
                                            fg,
                                            bg: card_bg,
                                        })
                                    })
                                    .drag_over::<DraggedGroup>(move |style, _, _, _| {
                                        style.border_color(fg)
                                    })
                                    .drag_over::<DraggedContext>(move |style, _, _, _| {
                                        style.bg(fg.opacity(0.18))
                                    })
                                    .on_drop(cx.listener(
                                        move |this, dragged: &DraggedGroup, _, cx| {
                                            this.update_context_config(cx, |cfg| {
                                                cfg.move_group_before(&dragged.id, &drop_id)
                                            });
                                        },
                                    ))
                                    .on_drop(cx.listener(
                                        move |this, dragged: &DraggedContext, _, cx| {
                                            this.drop_context(
                                                &dragged.id,
                                                DropTarget::Group(&drop_group_id),
                                                cx,
                                            );
                                        },
                                    ))
                                    .debug_selector(move || selector.clone())
                                    .px_1p5()
                                    .py_1()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(fg.opacity(0.08)))
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .w(px(12.0))
                                            .text_center()
                                            .text_size(px(10.0))
                                            .text_color(muted)
                                            .child(if collapsed { "▸" } else { "▾" }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(fg)
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(muted)
                                            .child(format!("{count}")),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.update_context_config(cx, |cfg| {
                                            cfg.toggle_group_collapsed(&toggle_id)
                                        });
                                    }))
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(
                                            move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                this.open_context_menu(
                                                    ContextMenuTarget::Group {
                                                        group_id: id.clone(),
                                                    },
                                                    ev.position,
                                                    cx,
                                                );
                                            },
                                        ),
                                    )
                                    .into_any_element();
                            }
                            SidebarRowSpec::Context { id, grouped } => {
                                (contexts_by_id[id.as_str()], grouped)
                            }
                        };
                        let index = catalog_index[ctx.id.as_str()];
                        let group = cx
                            .global::<AppState>()
                            .ai_context_config
                            .effective_group(&ctx.id)
                            .map(str::to_string);
                        let dragged = DraggedContext {
                            id: ctx.id.clone(),
                            name: ctx.name.clone(),
                            index,
                            group: group.clone(),
                        };
                        let drop_id = ctx.id.clone();
                        let over_id = ctx.id.clone();
                        let ctx_cloned = ctx.clone();
                        let ctx_shell = ctx.clone();
                        let ctx_id = ctx.id.clone();
                        let ctx_menu_id = ctx.id.clone();
                                                let is_selected = selected_id == Some(ctx.id.as_str());
                        let (swatch_rgb, _) = self.scheme.custom_color(ctx.color);
                        let swatch = swatch_rgb.to_hsla();

                        let live_in_ctx = all_sessions
                                    .iter()
                                    .filter(|s| s.context_id.as_deref() == Some(ctx.id.as_str()));
                                let mut ctx_open_count = 0usize;
                                let mut has_error = false;
                                let mut has_working = false;
                                let mut has_waiting = false;
                                let mut has_done = false;
                                for s in live_in_ctx {
                                    if !s.pinned {
                                        ctx_open_count += 1;
                                    }
                                    match s.activity {
                                        AgentActivity::Error => has_error = true,
                                        AgentActivity::Working => has_working = true,
                                        AgentActivity::Waiting => has_waiting = true,
                                        AgentActivity::Done => has_done = true,
                                        AgentActivity::Idle => {}
                                    }
                                }
                                ctx_open_count += dormant_sessions
                                    .iter()
                                    .filter(|r| {
                                        r.context_id == ctx.id
                                            && classify_dormant_record(r, now)
                                                == SessionBucket::Open
                                    })
                                    .count();

                                let has_chips = is_selected
                                    && (ctx.context_files.any() || !ctx.sub_repos.is_empty());

                                let card = div()
                                    .id(SharedString::from(format!("ctx-card-{}", ctx.id)))
.drag_over::<DraggedContext>(move |style, dragged, _, _| {
    if dragged.id == over_id {
        return style;
    }
    let style = style.border_color(fg);
    if drop_lands_after(dragged.index, index, dragged.group == group) {
        style.border_b_2()
    } else {
        style.border_t_2()
    }
})
.on_drop(cx.listener(move |this, dragged: &DraggedContext, _, cx| {
    this.drop_context(&dragged.id, DropTarget::Context(&drop_id), cx);
}))
                                    .rounded_sm()
                                    .bg(if is_selected {
                                        card_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .border_1()
                                    .border_color(if is_selected {
                                        swatch.opacity(0.55)
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("ctx-row-{}", ctx.id)))
                                            .debug_selector({
                                                let id = ctx.id.clone();
                                                move || format!("ctx-row-{id}")
                                            })
                                            .on_drag(dragged, move |dragged, offset, _, cx| {
    let name = dragged.name.clone();
    cx.new(|_| DragLabel {
        name,
        offset,
        fg,
        bg: card_bg,
    })
})
.px_1p5()
                                            .py_1()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(fg.opacity(0.08)))
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if this.ai_panel.selected_context_id.as_deref()
                                                    == Some(ctx_id.as_str())
                                                {
                                                    this.select_ai_context(None, window, cx);
                                                } else {
                                                    this.select_ai_context(
                                                        Some(ctx_id.clone()),
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            }))
                                            .on_mouse_down(
                                                MouseButton::Right,
                                                cx.listener(
                                                    move |this,
                                                          ev: &gpui::MouseDownEvent,
                                                          _,
                                                          cx| {
                                                        cx.stop_propagation();
                                                        this.open_context_menu(
                                                            ContextMenuTarget::Hub {
                                                                context_id: ctx_menu_id.clone(),
                                                            },
                                                            ev.position,
                                                            cx,
                                                        );
                                                    },
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .w(px(3.0))
                                                    .h(px(16.0))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(swatch),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .text_size(px(11.0))
                                                    .font_weight(if is_selected {
                                                        gpui::FontWeight::BOLD
                                                    } else {
                                                        gpui::FontWeight::MEDIUM
                                                    })
                                                    .text_color(fg)
                                                    .truncate()
                                                    .child(ctx.name.clone()),
                                            )
                                            .when(has_error, |d| {
                                                d.child(
                                                    div()
                                                        .w(px(6.0))
                                                        .h(px(6.0))
                                                        .rounded_full()
                                                        .bg(error_col),
                                                )
                                            })
                                            .when(!has_error && has_working, |d| {
                                                d.child(
                                                    div()
                                                        .w(px(6.0))
                                                        .h(px(6.0))
                                                        .rounded_full()
                                                        .bg(working_col),
                                                )
                                            })
                                            .when(
                                                !has_error && !has_working && has_waiting,
                                                |d| {
                                                    d.child(
                                                        div()
                                                            .w(px(6.0))
                                                            .h(px(6.0))
                                                            .rounded_full()
                                                            .bg(waiting_col),
                                                    )
                                                },
                                            )
                                            .when(
                                                !has_error
                                                    && !has_working
                                                    && !has_waiting
                                                    && has_done,
                                                |d| {
                                                    d.child(
                                                        div()
                                                            .w(px(6.0))
                                                            .h(px(6.0))
                                                            .rounded_full()
                                                            .bg(done_col),
                                                    )
                                                },
                                            )
                                            .when(ctx_open_count > 0, |d| {
                                                d.child(
                                                    div()
                                                        .px_1p5()
                                                        .rounded_full()
                                                        .bg(swatch.opacity(0.22))
                                                        .text_size(px(9.5))
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(fg)
                                                        .child(format!("{ctx_open_count}")),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ctx-shell-{}",
                                                        ctx.id
                                                    )))
                                                    .debug_selector({
                                                        let id = ctx.id.clone();
                                                        move || format!("ctx-shell-{id}")
                                                    })
                                                    .px_1()
                                                    .rounded_sm()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(fg.opacity(0.16)))
                                                    .text_size(px(10.0))
                                                    .text_color(muted)
                                                    .child(">_")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.new_clean_tab_in_context(
                                                                Some(&ctx_shell),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "ctx-plus-{}",
                                                        ctx.id
                                                    )))
                                                    .debug_selector({
                                                        let id = ctx.id.clone();
                                                        move || format!("ctx-plus-{id}")
                                                    })
                                                    .px_1p5()
                                                    .rounded_sm()
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(fg.opacity(0.16)))
                                                    .text_xs()
                                                    .text_color(fg)
                                                    .child("+")
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            let agent =
                                                                this.ai_panel.selected_agent;
                                                            this.launch_context_agent(
                                                                &ctx_cloned,
                                                                None,
                                                                Some(agent),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            ),
                                    )
                                    .when(has_chips, |d| {
                                        let mut doc_kinds = Vec::new();
                                        if ctx.context_files.agents_md {
                                            doc_kinds.push(ContextFileKind::AgentsMd);
                                        }
                                        if ctx.context_files.claude_md {
                                            doc_kinds.push(ContextFileKind::ClaudeMd);
                                        }
                                        if ctx.context_files.context_md {
                                            doc_kinds.push(ContextFileKind::ContextMd);
                                        }
                                        d.child(
                                            div()
                                                .px_2()
                                                .pb_1p5()
                                                .flex()
                                                .flex_wrap()
                                                .gap_1()
                                                .children(doc_kinds.into_iter().enumerate().map(
                                                    |(di, kind)| {
                                                        let ctx_doc = ctx.clone();
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "ctx-doc-{}-{di}",
                                                                ctx.id
                                                            )))
                                                            .px_1()
                                                            .py_0p5()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .bg(fg.opacity(0.06))
                                                            .hover(|s| s.bg(fg.opacity(0.14)))
                                                            .text_size(px(8.5))
                                                            .text_color(muted)
                                                            .child(kind.filename())
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    cx.stop_propagation();
                                                                    this.open_or_scaffold_context_doc(
                                                                        &ctx_doc,
                                                                        kind,
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                    },
                                                ))
                                                .children(
                                                    ctx.sub_repos.iter().take(6).enumerate().map(
                                                        |(ri, repo)| {
                                                            let ctx_repo = ctx.clone();
                                                            let repo_path = repo.path.clone();
                                                            let repo_name = repo.name.clone();
                                                            div()
                                                                .id(SharedString::from(format!(
                                                                    "ctx-repo-{}-{ri}",
                                                                    ctx.id
                                                                )))
                                                                .px_1()
                                                                .py_0p5()
                                                                .rounded_sm()
                                                                .cursor_pointer()
                                                                .bg(swatch.opacity(0.12))
                                                                .hover(|s| {
                                                                    s.bg(swatch.opacity(0.24))
                                                                })
                                                                .text_size(px(8.5))
                                                                .text_color(fg.opacity(0.85))
                                                                .child(repo_name)
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        cx.stop_propagation();
                                                                        let agent = this
                                                                            .ai_panel
                                                                            .selected_agent;
                                                                        this.launch_context_agent(
                                                                            &ctx_repo,
                                                                            Some(
                                                                                repo_path.as_path(),
                                                                            ),
                                                                            Some(agent),
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                ))
                                                        },
                                                    ),
                                                ),
                                        )
                                    });
if grouped {
    div().pl_3().child(card).into_any_element()
} else {
    card.into_any_element()
}
})),
                    ),
            )
            // Collapsible SKILLS Section (only rendered when enabled in Settings)
            .when(show_skills, |d| {
                d.child(
                    div()
                        .when(skills_open, |d| d.h(px(skills_h)).flex_shrink_0())
                    .flex()
                    .flex_col()
                    .when(skills_open, |d| {
                        d.child(
                            div()
                                .id("skills-resize-handle")
                                .h(px(5.0))
                                .w_full()
                                .cursor(CursorStyle::ResizeUpDown)
                                .border_t_1()
                                .border_color(border)
                                .hover(|s| s.bg(accent_hsla.opacity(0.45)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.resize_drag = Some(ResizeDrag::SkillsHeight {
                                            start_y: f32::from(ev.position.y),
                                            start_height: this.ai_panel.skills_height,
                                        });
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .when(!skills_open, |d| d.border_t_1().border_color(border))
                    .child(
                        div()
                            .id("sidebar-section-skills")
                            .debug_selector(|| "sidebar-section-skills".into())
                            .px_2()
                            .py_1()
                            .cursor_pointer()
                            .bg(fg.opacity(0.03))
                            .hover(|s| s.bg(fg.opacity(0.08)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ai_panel.skills_section_open =
                                    !this.ai_panel.skills_section_open;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(muted)
                                            .child(if skills_open { "▾" } else { "▸" }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(fg)
                                            .child(format!("SKILLS ({filtered_skill_count})")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("sidebar-skill-launcher-btn")
                                    .debug_selector(|| "sidebar-skill-launcher-btn".into())
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(fg.opacity(0.14)))
                                    .text_size(px(9.5))
                                    .text_color(muted)
                                    .child("⌘⇧S")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.open_skill_launcher(window, cx);
                                    })),
                            ),
                    )
                    .when(skills_open, |d| {
                        d.child(
                            div()
                                .id("sidebar-skills-scroll")
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .px_1p5()
                                .py_1()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(skill_groups.into_iter().map(|(scope, label, items)| {
                                    let scope_key = scope.label();
                                    let expanded = !q_lower.is_empty()
                                        || !self.ai_panel.collapsed_skill_groups.contains(&scope);
                                    let count = items.len();
                                    div()
                                        .id(SharedString::from(format!("skill-folder-{scope_key}")))
                                        .flex()
                                        .flex_col()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "skill-folder-hdr-{scope_key}"
                                                )))
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .bg(fg.opacity(0.04))
                                                .hover(|s| s.bg(fg.opacity(0.09)))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_1()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if !this
                                                        .ai_panel
                                                        .collapsed_skill_groups
                                                        .remove(&scope)
                                                    {
                                                        this.ai_panel
                                                            .collapsed_skill_groups
                                                            .insert(scope);
                                                    }
                                                    cx.notify();
                                                }))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .child(
                                                            div()
                                                                .text_size(px(9.5))
                                                                .text_color(muted)
                                                                .child(if expanded {
                                                                    "▾"
                                                                } else {
                                                                    "▸"
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(10.0))
                                                                .font_weight(
                                                                    gpui::FontWeight::SEMIBOLD,
                                                                )
                                                                .text_color(fg.opacity(0.85))
                                                                .truncate()
                                                                .child(label),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .px_1()
                                                        .rounded_sm()
                                                        .bg(fg.opacity(0.08))
                                                        .text_size(px(9.0))
                                                        .text_color(muted)
                                                        .child(format!("{count}")),
                                                ),
                                        )
                                        .when(expanded, |d| {
                                            d.child(
                                                div()
                                                    .ml_2()
                                                    .pl_1()
                                                    .border_l_1()
                                                    .border_color(border)
                                                    .flex()
                                                    .flex_col()
                                                    .gap_0p5()
                                                    .children(items.into_iter().map(|skill| {
                                                        let skill_stage = skill.clone();
                                                        let skill_menu = skill.clone();
                                                        let skill_run = skill.clone();
                                                        div()
                                                            .id(SharedString::from(format!(
                                                                "skill-row-{}",
                                                                skill.name
                                                            )))
                                                            .px_1p5()
                                                            .py_0p5()
                                                            .rounded_sm()
                                                            .cursor_pointer()
                                                            .hover(|s| s.bg(fg.opacity(0.09)))
                                                            .flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .gap_1()
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.launch_skill(
                                                                        &skill_stage,
                                                                        TriggerMode::NoGatilho,
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .on_mouse_down(
                                                                MouseButton::Right,
                                                                cx.listener(
                                                                    move |this,
                                                                          ev: &gpui::MouseDownEvent,
                                                                          _,
                                                                          cx| {
                                                                        cx.stop_propagation();
                                                                        this.open_context_menu(
                                                                            ContextMenuTarget::Skill {
                                                                                skill: skill_menu
                                                                                    .clone(),
                                                                            },
                                                                            ev.position,
                                                                            cx,
                                                                        );
                                                                    },
                                                                ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .flex()
                                                                    .flex_col()
                                                                    .child(
                                                                        div()
                                                                            .text_size(px(11.0))
                                                                            .font_weight(
                                                                                gpui::FontWeight::MEDIUM,
                                                                            )
                                                                            .text_color(fg)
                                                                            .truncate()
                                                                            .child(
                                                                                skill.name.clone(),
                                                                            ),
                                                                    )
                                                                    .when(
                                                                        !skill.description.is_empty(),
                                                                        |d| {
                                                                            d.child(
                                                                                div()
                                                                                    .text_size(px(9.5))
                                                                                    .text_color(muted)
                                                                                    .truncate()
                                                                                    .child(
                                                                                        skill
                                                                                            .description
                                                                                            .clone(),
                                                                                    ),
                                                                            )
                                                                        },
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id(SharedString::from(format!(
                                                                        "skill-run-{}",
                                                                        skill.name
                                                                    )))
                                                                    .px_1p5()
                                                                    .py_0p5()
                                                                    .rounded_sm()
                                                                    .cursor_pointer()
                                                                    .bg(accent_hsla.opacity(0.22))
                                                                    .hover(|s| {
                                                                        s.bg(accent_hsla.opacity(0.42))
                                                                    })
                                                                    .text_size(px(10.0))
                                                                    .text_color(fg)
                                                                    .child("▶")
                                                                    .on_click(cx.listener(
                                                                        move |this, _, window, cx| {
                                                                            cx.stop_propagation();
                                                                            this.launch_skill(
                                                                                &skill_run,
                                                                                TriggerMode::Immediate,
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    )),
                                                            )
                                                    })),
                                            )
                                        })
                                })),
                        )
                    }),
                )
            })
            .child(
                div()
                    .p_2()
                    .border_t_1()
                    .border_color(border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .child(
                        div()
                            .id("sidebar-new-context-btn")
                            .flex_1()
                            .py_1()
                            .px_2()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(accent_hsla.opacity(0.22))
                            .hover(|s| s.bg(accent_hsla.opacity(0.35)))
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .text_center()
                            .child("+ New Context")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_context_modal(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("sidebar-roots-btn")
                            .py_1()
                            .px_2p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(fg.opacity(0.08))
                            .hover(|s| s.bg(fg.opacity(0.16)))
                            .text_xs()
                            .text_color(fg)
                            .child(tr("Manage Roots"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ai_panel.roots_popover_open =
                                    !this.ai_panel.roots_popover_open;
                                if this.ai_panel.roots_popover_open {
                                    let focus =
                                        this.ai_panel.new_root_input.read(cx).focus_handle.clone();
                                    focus.focus(window, cx);
                                } else {
                                    this.focus_active_terminal(window, cx);
                                }
                                cx.notify();
                            })),
                    ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_sidebar_session_row(
        &self,
        item: SidebarSessionItem,
        active_tab_id: Option<u64>,
        show_context_badge: bool,
        done_col: gpui::Hsla,
        working_col: gpui::Hsla,
        waiting_col: gpui::Hsla,
        error_col: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let fg = self.scheme.foreground.to_hsla();
        let muted = fg.opacity(0.58);
        let accent_hsla = self.scheme.remote.to_hsla();
        let tab_idx = item.tab_idx;
        let tab_id = item.tab_id;
        let is_active = active_tab_id == Some(tab_id);
        let swatch = self.scheme.custom_color(item.color).0.to_hsla();
        let dot_col = match item.activity {
            AgentActivity::Working => working_col,
            AgentActivity::Waiting => waiting_col,
            AgentActivity::Done => done_col,
            AgentActivity::Error => error_col,
            AgentActivity::Idle => fg.opacity(0.26),
        };
        let status_bg = match item.activity {
            AgentActivity::Working => working_col.opacity(if is_active { 0.24 } else { 0.14 }),
            AgentActivity::Waiting => waiting_col.opacity(if is_active { 0.24 } else { 0.14 }),
            AgentActivity::Done => done_col.opacity(if is_active { 0.22 } else { 0.12 }),
            AgentActivity::Error => error_col.opacity(if is_active { 0.24 } else { 0.14 }),
            AgentActivity::Idle => {
                if is_active {
                    accent_hsla.opacity(0.20)
                } else {
                    gpui::transparent_black()
                }
            }
        };

        div()
            .id(SharedString::from(format!("sidebar-session-{tab_id}")))
            .debug_selector(move || format!("sidebar-session-{tab_id}"))
            .px_1p5()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .bg(status_bg)
            .border_1()
            .border_color(if is_active {
                accent_hsla.opacity(0.45)
            } else {
                gpui::transparent_black()
            })
            .hover(|s| s.bg(fg.opacity(0.09)))
            .flex()
            .items_center()
            .gap_1()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.view_mode = crate::window::ViewMode::Terminal;
                this.select_tab(tab_idx, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| {
                    this.request_close_tab(tab_idx, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_context_menu(ContextMenuTarget::Session { tab_id }, ev.position, cx);
                }),
            )
            .child(
                div()
                    .w(px(3.0))
                    .h(px(14.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(swatch.opacity(if is_active { 1.0 } else { 0.78 })),
            )
            .child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(dot_col),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.0))
                    .font_weight(if is_active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .text_color(if is_active || item.activity != AgentActivity::Idle {
                        fg
                    } else {
                        muted
                    })
                    .truncate()
                    .child(item.title),
            )
            .when(show_context_badge, |d| {
                d.when_some(item.context_name, |d, cname| {
                    d.child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .bg(fg.opacity(0.08))
                            .text_size(px(8.5))
                            .text_color(muted)
                            .max_w(px(62.0))
                            .truncate()
                            .child(cname),
                    )
                })
            })
            // Right-aligned: context pie (1/8 steps) then agent icon. No text.
            .when_some(item.context_pct, |d, pct| {
                let pie_col = match pct {
                    0..=59 => done_col,
                    60..=84 => waiting_col,
                    _ => error_col,
                };
                d.child(
                    svg()
                        .path(format!("icons/pie-{}.svg", (u32::from(pct) * 8 + 50) / 100))
                        .size(px(12.0))
                        .flex_shrink_0()
                        .text_color(pie_col),
                )
            })
            .when_some(item.agent_profile, |d, agent| {
                d.child(
                    svg()
                        .path(format!("icons/agent-{}.svg", agent.id()))
                        .size(px(12.0))
                        .flex_shrink_0()
                        .text_color(fg.opacity(0.7)),
                )
            })
            .when(item.pane_count > 1, |d| {
                d.child(
                    div()
                        .px_1()
                        .rounded_sm()
                        .bg(fg.opacity(0.10))
                        .text_size(px(8.5))
                        .text_color(muted)
                        .child(format!("⬒{}", item.pane_count)),
                )
            })
            .child(
                div()
                    .id(SharedString::from(format!("sidebar-session-pin-{tab_id}")))
                    .debug_selector(move || format!("sidebar-session-pin-{tab_id}"))
                    .px_0p5()
                    .rounded_sm()
                    .hover(|s| s.bg(fg.opacity(0.18)))
                    .text_size(px(10.0))
                    .text_color(if item.pinned { waiting_col } else { muted })
                    .child(if item.pinned { "★" } else { "☆" })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_pin_tab(tab_id, cx);
                    })),
            )
            .child(
                div()
                    .id(SharedString::from(format!("sidebar-session-edit-{tab_id}")))
                    .debug_selector(move || format!("sidebar-session-edit-{tab_id}"))
                    .px_0p5()
                    .rounded_sm()
                    .hover(|s| s.bg(fg.opacity(0.18)))
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child("✎")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_customize_for_tab(tab_id, window, cx);
                    })),
            )
            .child(
                div()
                    .id(SharedString::from(format!(
                        "sidebar-session-close-{tab_id}"
                    )))
                    .debug_selector(move || format!("sidebar-session-close-{tab_id}"))
                    .px_1()
                    .rounded_sm()
                    .hover(|s| s.bg(fg.opacity(0.18)))
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child("×")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.request_close_tab(tab_idx, window, cx);
                    })),
            )
            .into_any_element()
    }

    fn render_saved_session_row(
        &self,
        rec: WorkspaceSessionRecord,
        waiting_col: gpui::Hsla,
        now: u64,
        show_context_badge: bool,
        show_age: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let fg = self.scheme.foreground.to_hsla();
        let muted = fg.opacity(0.56);
        let ctx_meta = (!rec.context_id.trim().is_empty())
            .then(|| {
                self.ai_panel
                    .catalog
                    .contexts
                    .iter()
                    .find(|c| c.id == rec.context_id)
                    .map(|c| (c.name.clone(), c.color))
            })
            .flatten();
        let ctx_name = ctx_meta.as_ref().map(|(n, _)| n.clone());
        let ctx_color = rec
            .parsed_color()
            .or_else(|| ctx_meta.as_ref().map(|(_, c)| *c))
            .unwrap_or(CustomColor::Blue);
        let swatch = self.scheme.custom_color(ctx_color).0.to_hsla();
        let rec_id = rec.id.clone();
        let id_click = rec_id.clone();
        let id_menu = rec_id.clone();
        let id_resume = rec_id.clone();
        let id_pin = rec_id.clone();
        let id_edit = rec_id.clone();
        let id_del = rec_id.clone();
        let dbg_row = rec_id.clone();
        let dbg_resume = rec_id.clone();
        let dbg_pin = rec_id.clone();
        let dbg_edit = rec_id.clone();
        let dbg_del = rec_id.clone();
        let title = rec.display_title().to_string();
        let agent_profile = rec.agent_profile;
        let pinned = rec.pinned;
        let age_label = show_age.then(|| format_relative_age(rec.last_active_at_ms, now));

        div()
            .id(SharedString::from(format!("sidebar-saved-{rec_id}")))
            .debug_selector(move || format!("sidebar-saved-{dbg_row}"))
            .px_1p5()
            .py_1()
            .rounded_sm()
            .cursor_pointer()
            .hover(|s| s.bg(fg.opacity(0.08)))
            .flex()
            .items_center()
            .gap_1()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.resume_workspace_session(id_click.clone(), false, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_context_menu(
                        ContextMenuTarget::SavedSession {
                            session_id: id_menu.clone(),
                        },
                        ev.position,
                        cx,
                    );
                }),
            )
            .child(
                div()
                    .w(px(3.0))
                    .h(px(14.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(swatch.opacity(0.42)),
            )
            .child(
                div()
                    .text_size(px(8.5))
                    .text_color(muted)
                    .flex_shrink_0()
                    .child("○"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.0))
                    .text_color(fg.opacity(0.76))
                    .truncate()
                    .child(title),
            )
            .when(show_context_badge, |d| {
                d.when_some(ctx_name, |d, cname| {
                    d.child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .bg(fg.opacity(0.08))
                            .text_size(px(8.5))
                            .text_color(muted)
                            .max_w(px(62.0))
                            .truncate()
                            .child(cname),
                    )
                })
            })
            .when_some(age_label, |d, age| {
                d.child(
                    div()
                        .px_1()
                        .rounded_sm()
                        .bg(fg.opacity(0.07))
                        .text_size(px(8.5))
                        .text_color(muted)
                        .flex_shrink_0()
                        .child(age),
                )
            })
            .when_some(agent_profile, |d, agent| {
                d.child(
                    svg()
                        .path(format!("icons/agent-{}.svg", agent.id()))
                        .size(px(12.0))
                        .flex_shrink_0()
                        .text_color(fg.opacity(0.62)),
                )
            })
            .child(
                div()
                    .id(SharedString::from(format!("sidebar-saved-resume-{rec_id}")))
                    .debug_selector(move || format!("sidebar-saved-resume-{dbg_resume}"))
                    .px_0p5()
                    .rounded_sm()
                    .hover(|s| s.bg(fg.opacity(0.18)))
                    .text_size(px(9.0))
                    .text_color(muted)
                    .child("▶")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.resume_workspace_session(id_resume.clone(), false, window, cx);
                    })),
            )
            .child(
                div()
                    .id(SharedString::from(format!("sidebar-saved-pin-{rec_id}")))
                    .debug_selector(move || format!("sidebar-saved-pin-{dbg_pin}"))
                    .px_0p5()
                    .rounded_sm()
                    .hover(|s| s.bg(fg.opacity(0.18)))
                    .text_size(px(10.0))
                    .text_color(if pinned { waiting_col } else { muted })
                    .child(if pinned { "★" } else { "☆" })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.global_mut::<AppState>()
                            .workspace_sessions
                            .toggle_pin(&id_pin);
                        crate::app_state::notify_all_windows_workspace_sessions(cx);
                    })),
            )
            .child(
                div()
                    .id(SharedString::from(format!("sidebar-saved-edit-{rec_id}")))
                    .debug_selector(move || format!("sidebar-saved-edit-{dbg_edit}"))
                    .px_0p5()
                    .rounded_sm()
                    .hover(|s| s.bg(fg.opacity(0.18)))
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child("✎")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_customize_for_saved_session(id_edit.clone(), window, cx);
                    })),
            )
            .child(
                div()
                    .id(SharedString::from(format!("sidebar-saved-delete-{rec_id}")))
                    .debug_selector(move || format!("sidebar-saved-delete-{dbg_del}"))
                    .px_1()
                    .rounded_sm()
                    .hover(|s| s.bg(fg.opacity(0.18)))
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child("×")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.delete_workspace_session(id_del.clone(), window, cx);
                    })),
            )
            .into_any_element()
    }

    pub fn render_empty_context_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = self.scheme.background.to_hsla();
        let card_bg = self.scheme.overview_bg.to_hsla();
        let fg = self.scheme.foreground.to_hsla();
        let muted = fg.opacity(0.62);
        let border = fg.opacity(0.14);
        let accent = self.scheme.remote.to_hsla();

        let Some(ctx) = self.ai_panel.active_context().cloned() else {
            return div()
                .size_full()
                .bg(bg)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .text_base()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child("No active terminal session"),
                        )
                        .child(
                            div()
                                .id("empty-all-new-tab")
                                .px_4()
                                .py_2()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(accent)
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(gpui::white())
                                .child("+ New Terminal")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.new_tab(None, None, None, false, window, cx);
                                })),
                        ),
                )
                .into_any_element();
        };

        let live_ws_ids: HashSet<String> = self
            .tabs
            .iter()
            .filter_map(|t| t.read(cx).workspace_session_id.clone())
            .collect();
        let dormant_for_ctx: Vec<WorkspaceSessionRecord> = cx
            .global::<AppState>()
            .workspace_sessions
            .sessions
            .iter()
            .filter(|rec| rec.context_id == ctx.id && !live_ws_ids.contains(&rec.id))
            .take(6)
            .cloned()
            .collect();

        let ctx_shell = ctx.clone();
        let ctx_finder = ctx.clone();
        let ctx_doc_a = ctx.clone();
        let ctx_doc_c = ctx.clone();
        let ctx_doc_x = ctx.clone();
        let path_display = format_with_tilde(&ctx.path);
        let docs = [
            (
                ContextFileKind::AgentsMd,
                ctx.context_files.agents_md,
                ctx_doc_a,
            ),
            (
                ContextFileKind::ClaudeMd,
                ctx.context_files.claude_md,
                ctx_doc_c,
            ),
            (
                ContextFileKind::ContextMd,
                ctx.context_files.context_md,
                ctx_doc_x,
            ),
        ];

        div()
            .id("empty-context-panel")
            .size_full()
            .bg(bg)
            .overflow_y_scroll()
            .p_6()
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(680.0))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .p_4()
                            .rounded_lg()
                            .bg(card_bg)
                            .border_1()
                            .border_color(border)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(fg)
                                            .child(ctx.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .id("empty-open-finder")
                                            .px_2p5()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(fg.opacity(0.10))
                                            .hover(|s| s.bg(fg.opacity(0.18)))
                                            .text_xs()
                                            .text_color(fg)
                                            .child("Open in Finder")
                                            .on_click(move |_, _, _| {
                                                let _ = open::that_detached(&ctx_finder.path);
                                            }),
                                    ),
                            )
                            .child(div().text_xs().text_color(muted).child(path_display))
                            .child(
                                div()
                                    .pt_2()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("empty-new-shell")
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(accent)
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(gpui::white())
                                            .child("+ New Terminal")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.launch_context_agent(
                                                    &ctx_shell, None, None, window, cx,
                                                );
                                            })),
                                    )
                                    .children(AgentProfile::PRIMARY_SKILL_AGENTS.iter().map(
                                        |agent| {
                                            let agent = *agent;
                                            let c = ctx.clone();
                                            div()
                                                .id(SharedString::from(format!(
                                                    "empty-launch-{}",
                                                    agent.id()
                                                )))
                                                .px_3()
                                                .py_1p5()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .bg(fg.opacity(0.10))
                                                .hover(|s| s.bg(fg.opacity(0.18)))
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("Launch {}", agent.label()))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.launch_context_agent(
                                                            &c,
                                                            None,
                                                            Some(agent),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                        },
                                    ))
                                    .child(
                                        div()
                                            .id("empty-open-skill-launcher")
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(fg.opacity(0.10))
                                            .hover(|s| s.bg(fg.opacity(0.18)))
                                            .text_xs()
                                            .text_color(fg)
                                            .child("Skill Launcher (⌘⇧S)")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_skill_launcher(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .when(!dormant_for_ctx.is_empty(), |d| {
                        d.child(
                            div()
                                .p_4()
                                .rounded_lg()
                                .bg(card_bg)
                                .border_1()
                                .border_color(border)
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(muted)
                                        .child(format!(
                                            "SAVED CONVERSATIONS ({})",
                                            dormant_for_ctx.len()
                                        )),
                                )
                                .children(dormant_for_ctx.into_iter().map(|rec| {
                                    let rec_id = rec.id.clone();
                                    let id_resume = rec_id.clone();
                                    let id_del = rec_id.clone();
                                    let title = rec.display_title().to_string();
                                    let subtopic = rec.subtopic.clone();
                                    let agent = rec.agent_profile.map(|a| a.label());
                                    div()
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded_md()
                                        .bg(fg.opacity(0.05))
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_xs()
                                                .text_color(fg)
                                                .truncate()
                                                .child(title),
                                        )
                                        .when_some(subtopic, |r, topic| {
                                            r.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(accent.opacity(0.18))
                                                    .text_size(px(10.0))
                                                    .text_color(fg)
                                                    .child(format!("#{topic}")),
                                            )
                                        })
                                        .when_some(agent, |r, a| {
                                            r.child(
                                                div()
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .bg(fg.opacity(0.08))
                                                    .text_size(px(10.0))
                                                    .text_color(muted)
                                                    .child(a),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "empty-resume-{rec_id}"
                                                )))
                                                .px_2()
                                                .py_0p5()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .bg(accent.opacity(0.24))
                                                .hover(|s| s.bg(accent.opacity(0.36)))
                                                .text_xs()
                                                .text_color(fg)
                                                .child("▶ Resume")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.resume_workspace_session(
                                                            id_resume.clone(),
                                                            false,
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "empty-delete-saved-{rec_id}"
                                                )))
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(fg.opacity(0.16)))
                                                .text_xs()
                                                .text_color(muted)
                                                .child("×")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.delete_workspace_session(
                                                            id_del.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                        )
                                })),
                        )
                    })
                    .child(
                        div()
                            .p_4()
                            .rounded_lg()
                            .bg(card_bg)
                            .border_1()
                            .border_color(border)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(muted)
                                    .child("CONTEXT FILES"),
                            )
                            .child(div().flex().flex_wrap().gap_2().children(
                                docs.into_iter().map(|(kind, present, c)| {
                                    div()
                                        .id(SharedString::from(format!(
                                            "doc-chip-{}",
                                            kind.filename()
                                        )))
                                        .px_2p5()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(if present {
                                            accent.opacity(0.22)
                                        } else {
                                            fg.opacity(0.06)
                                        })
                                        .border_1()
                                        .border_color(if present {
                                            accent.opacity(0.50)
                                        } else {
                                            border
                                        })
                                        .text_xs()
                                        .text_color(fg)
                                        .child(if present {
                                            kind.filename().to_string()
                                        } else {
                                            format!("+ {}", kind.filename())
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_or_scaffold_context_doc(&c, kind, window, cx);
                                        }))
                                }),
                            )),
                    )
                    .when(!ctx.sub_repos.is_empty(), |d| {
                        d.child(
                            div()
                                .p_4()
                                .rounded_lg()
                                .bg(card_bg)
                                .border_1()
                                .border_color(border)
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(muted)
                                        .child(format!(
                                            "SUB-REPOSITORIES ({})",
                                            ctx.sub_repos.len()
                                        )),
                                )
                                .child(div().flex().flex_wrap().gap_1p5().children(
                                    ctx.sub_repos.iter().map(|repo| {
                                        let c = ctx.clone();
                                        let p = repo.path.clone();
                                        let label = match (&repo.group, &repo.git_branch) {
                                            (Some(g), Some(b)) => {
                                                format!("{g}/{} ({b})", repo.name)
                                            }
                                            (Some(g), None) => format!("{g}/{}", repo.name),
                                            (None, Some(b)) => format!("{} ({b})", repo.name),
                                            (None, None) => repo.name.clone(),
                                        };
                                        div()
                                            .id(SharedString::from(format!(
                                                "empty-subrepo-{}",
                                                p.display()
                                            )))
                                            .px_2p5()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(fg.opacity(0.08))
                                            .hover(|s| s.bg(fg.opacity(0.16)))
                                            .text_xs()
                                            .text_color(fg)
                                            .child(label)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.launch_context_agent(
                                                    &c,
                                                    Some(&p),
                                                    None,
                                                    window,
                                                    cx,
                                                );
                                            }))
                                    }),
                                )),
                        )
                    }),
            )
            .into_any_element()
    }

    pub fn render_ai_overlays(&self, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let mut out = Vec::new();
        let bg = self.scheme.titlebar.to_hsla();
        let card = self.scheme.background.to_hsla();
        let fg = self.scheme.titlebar_text.to_hsla();
        let muted = fg.opacity(0.6);
        let border = self.scheme.titlebar_text.to_rgba(0.18);
        let accent = self.scheme.remote;
        let accent_hsla = accent.to_hsla();

        if let Some(anchor) = self.ai_panel.add_menu {
            let row = |id: &'static str, label: &'static str| {
                div()
                    .id(id)
                    .debug_selector(move || id.to_string())
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(fg.opacity(0.1)))
                    .text_xs()
                    .text_color(fg)
                    .child(label)
            };
            out.push(
                div()
                    .id("add-menu-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.ai_panel.add_menu = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .id("add-menu")
                            .track_focus(&self.ai_panel.add_menu_focus)
                            .absolute()
                            .top(anchor.y + px(14.0))
                            .left((anchor.x - px(100.0)).max(px(8.0)))
                            .w(px(200.0))
                            .p_1p5()
                            .rounded_lg()
                            .bg(bg)
                            .border_1()
                            .border_color(border)
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(row("add-menu-root", tr("New Context Root…")).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.pick_ai_root_folder(RootKind::Scan, window, cx);
                                }),
                            ))
                            .child(
                                row("add-menu-folder", tr("Add Folder…")).on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.pick_ai_root_folder(RootKind::Folder, window, cx);
                                    },
                                )),
                            )
                            .child(
                                row("add-menu-group", tr("New Group…")).on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.open_name_prompt(
                                            NamePromptKind::NewGroup { assign: None },
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if self.ai_panel.roots_popover_open {
            let (roots, show_non_hub) = {
                let cfg = &cx.global::<AppState>().ai_context_config;
                (cfg.roots.clone(), cfg.show_non_hub_folders)
            };
            let hidden_list: Vec<(String, String)> = {
                let cfg = &cx.global::<AppState>().ai_context_config;
                self.ai_panel
                    .catalog
                    .contexts
                    .iter()
                    .filter(|c| cfg.is_hidden(&c.id))
                    .map(|c| (c.id.clone(), c.name.clone()))
                    .collect()
            };
            out.push(
                div()
                    .id("roots-popover")
                    .absolute()
                    .bottom(px(46.0))
                    .left(px(12.0))
                    .w(px(340.0))
                    .p_3()
                    .rounded_lg()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(fg)
                                    .child("Context Roots"),
                            )
                            .child(
                                div()
                                    .id("roots-toggle-non-hub")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(chip_bg(fg, show_non_hub, accent))
                                    .text_size(px(10.0))
                                    .text_color(fg)
                                    .child("Show non-hub")
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        let cfg =
                                            &mut cx.global_mut::<AppState>().ai_context_config;
                                        cfg.show_non_hub_folders = !cfg.show_non_hub_folders;
                                        cfg.save();
                                        crate::app_state::notify_all_windows_ai_contexts(cx);
                                    })),
                            ),
                    )
                    .children(roots.into_iter().enumerate().map(|(idx, r)| {
                        let display = format_with_tilde(Path::new(&r.path));
                        div()
                            .id(("root-item", idx))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(card.opacity(0.65))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1p5()
                            .child(
                                div()
                                    .id(("root-enable", idx))
                                    .flex_1()
                                    .min_w_0()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(if r.enabled { fg } else { muted })
                                    .truncate()
                                    .child(format!(
                                        "{} {}",
                                        if r.enabled { "☑" } else { "☐" },
                                        display
                                    ))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        let cfg =
                                            &mut cx.global_mut::<AppState>().ai_context_config;
                                        if let Some(item) = cfg.roots.get_mut(idx) {
                                            item.enabled = !item.enabled;
                                            cfg.save();
                                            crate::app_state::notify_all_windows_ai_contexts(cx);
                                        }
                                    })),
                            )
                            .child(if r.kind == RootKind::Folder {
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(fg.opacity(0.08))
                                    .text_size(px(10.0))
                                    .text_color(muted)
                                    .child(tr("Folder"))
                                    .into_any_element()
                            } else {
                                div()
                                    .id(("root-hubmode", idx))
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(chip_bg(fg, r.hub_mode, accent))
                                    .text_size(px(10.0))
                                    .text_color(fg)
                                    .child("Hub")
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        let cfg =
                                            &mut cx.global_mut::<AppState>().ai_context_config;
                                        if let Some(item) = cfg.roots.get_mut(idx) {
                                            item.hub_mode = !item.hub_mode;
                                            cfg.save();
                                            crate::app_state::notify_all_windows_ai_contexts(cx);
                                        }
                                    }))
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .id(("root-remove", idx))
                                    .px_1()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(muted)
                                    .child("×")
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        let cfg =
                                            &mut cx.global_mut::<AppState>().ai_context_config;
                                        if idx < cfg.roots.len() {
                                            cfg.remove_root(idx);
                                            cfg.save();
                                            crate::app_state::notify_all_windows_ai_contexts(cx);
                                        }
                                    })),
                            )
                    }))
                    .when(!hidden_list.is_empty(), |d| {
                        d.child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(fg)
                                .child(format!(
                                    "{} ({})",
                                    tr("Hidden contexts"),
                                    hidden_list.len()
                                )),
                        )
                        .child(
                            div()
                                .id("hidden-contexts")
                                .max_h(px(140.0))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(hidden_list.into_iter().map(|(id, name)| {
                                    let selector = format!("hidden-show-{id}");
                                    div()
                                        .flex_shrink_0()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .bg(card.opacity(0.65))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(selector.clone()))
                                                .debug_selector(move || selector.clone())
                                                .px_1p5()
                                                .py_0p5()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .bg(fg.opacity(0.08))
                                                .hover(|s| s.bg(fg.opacity(0.16)))
                                                .text_size(px(10.0))
                                                .text_color(fg)
                                                .child(tr("Show"))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.update_context_config(cx, |cfg| {
                                                        cfg.set_context_hidden(&id, false)
                                                    });
                                                })),
                                        )
                                })),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(div().flex_1().child(self.ai_panel.new_root_input.clone()))
                            .child(
                                div()
                                    .id("root-add-btn")
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(accent_hsla)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(gpui::white())
                                    .child("Add")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.add_ai_context_root(cx);
                                    })),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let Some(launcher) = &self.ai_panel.skill_launcher {
            let filtered = self.filtered_launcher_skills();
            let selected_agent = self.ai_panel.selected_agent;
            let active_ctx_name = self
                .ai_panel
                .active_context()
                .map(|c| c.name.clone())
                .unwrap_or_else(|| "Workspace".to_string());

            out.push(
                div()
                    .id("skill-launcher-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(gpui::black().opacity(0.45))
                    .flex()
                    .items_start()
                    .justify_center()
                    .pt(px(72.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.ai_panel.skill_launcher = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .id("skill-launcher-modal")
                            .w(px(540.0))
                            .max_w_full()
                            .rounded_lg()
                            .bg(bg)
                            .border_1()
                            .border_color(border)
                            .shadow_lg()
                            .p_3p5()
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(fg)
                                            .child(format!("Skill Launcher · {active_ctx_name}")),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .children(AgentProfile::PRIMARY_SKILL_AGENTS.iter().map(
                                                |agent| {
                                                    let agent = *agent;
                                                    let active = selected_agent == agent;
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "launcher-agent-{}",
                                                            agent.id()
                                                        )))
                                                        .px_2()
                                                        .py_0p5()
                                                        .rounded_md()
                                                        .cursor_pointer()
                                                        .bg(chip_bg(fg, active, accent))
                                                        .text_xs()
                                                        .font_weight(if active {
                                                            gpui::FontWeight::BOLD
                                                        } else {
                                                            gpui::FontWeight::NORMAL
                                                        })
                                                        .text_color(fg)
                                                        .child(agent.label())
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.select_ai_agent(agent, cx);
                                                            },
                                                        ))
                                                },
                                            )),
                                    ),
                            )
                            .child(launcher.search_input.clone())
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(muted)
                                    .child("Tab: switch AI (agy/claude/copilot/opencode) · Enter: open AI with draft · Shift+Enter: run immediately · Esc: close"),
                            )
                            .child(
                                div()
                                    .id("launcher-skills-list")
                                    .max_h(px(300.0))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .children(filtered.into_iter().take(60).enumerate().map(
                                        |(idx, skill)| {
                                            let selected = idx == launcher.selected_index;
                                            let s_stage = skill.clone();
                                            let s_run = skill.clone();
                                            div()
                                                .id(SharedString::from(format!(
                                                    "launcher-item-{}",
                                                    skill.name
                                                )))
                                                .px_2p5()
                                                .py_1p5()
                                                .rounded_md()
                                                .cursor_pointer()
                                                .bg(if selected {
                                                    accent_hsla.opacity(0.24)
                                                } else {
                                                    card.opacity(0.5)
                                                })
                                                .hover(|s| s.bg(fg.opacity(0.12)))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.ai_panel.skill_launcher = None;
                                                        this.launch_skill(
                                                            &s_stage,
                                                            TriggerMode::NoGatilho,
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap_1p5()
                                                                .child(
                                                                    div()
                                                                        .text_xs()
                                                                        .font_weight(
                                                                            gpui::FontWeight::SEMIBOLD,
                                                                        )
                                                                        .text_color(fg)
                                                                        .child(skill.name.clone()),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .px_1p5()
                                                                        .rounded_sm()
                                                                        .bg(fg.opacity(0.10))
                                                                        .text_size(px(10.0))
                                                                        .text_color(muted)
                                                                        .child(skill.scope.label()),
                                                                ),
                                                        )
                                                        .when(!skill.description.is_empty(), |d| {
                                                            d.child(
                                                                div()
                                                                    .text_size(px(11.0))
                                                                    .text_color(muted)
                                                                    .truncate()
                                                                    .child(skill.description.clone()),
                                                            )
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "launcher-run-{}",
                                                            skill.name
                                                        )))
                                                        .px_2()
                                                        .py_1()
                                                        .rounded_sm()
                                                        .cursor_pointer()
                                                        .bg(accent_hsla.opacity(0.28))
                                                        .hover(|s| s.bg(accent_hsla.opacity(0.45)))
                                                        .text_xs()
                                                        .text_color(fg)
                                                        .child("▶ Run")
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                cx.stop_propagation();
                                                                this.ai_panel.skill_launcher = None;
                                                                this.launch_skill(
                                                                    &s_run,
                                                                    TriggerMode::Immediate,
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        )),
                                                )
                                        },
                                    )),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let Some(prompt) = &self.ai_panel.name_prompt {
            let title = match prompt.kind {
                NamePromptKind::RenameContext(_) => tr("Rename…"),
                NamePromptKind::NewGroup { .. } => tr("New Group…"),
                NamePromptKind::RenameGroup(_) => tr("Rename Group…"),
            };
            let button = |id: &'static str, label: &'static str| {
                div()
                    .id(id)
                    .debug_selector(move || id.to_string())
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(fg.opacity(0.08))
                    .hover(|s| s.bg(fg.opacity(0.16)))
                    .text_xs()
                    .text_color(fg)
                    .child(label)
            };
            out.push(
                div()
                    .id("name-prompt-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui::black().opacity(0.45))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| this.close_name_prompt(window, cx)),
                    )
                    .child(
                        div()
                            .id("name-prompt")
                            .debug_selector(|| "name-prompt".to_string())
                            .w(px(340.0))
                            .p_4()
                            .rounded_lg()
                            .bg(bg)
                            .border_1()
                            .border_color(border)
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(fg)
                                    .child(title),
                            )
                            .child(prompt.input.clone())
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(button("name-prompt-cancel", tr("Cancel")).on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.close_name_prompt(window, cx)
                                        }),
                                    ))
                                    .child(button("name-prompt-save", tr("Save")).on_click(
                                        cx.listener(|this, _, window, cx| {
                                            this.submit_name_prompt(window, cx)
                                        }),
                                    )),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let Some(modal) = &self.ai_panel.new_context_modal {
            let roots = scan_roots(&cx.global::<AppState>().effective_ai_roots().0);
            let valid = modal.error.is_none();
            let init_git = modal.init_git;
            let create_agents = modal.create_agents_md;
            let create_ctx = modal.create_context_md;
            let root_idx = modal.root_index;
            out.push(
                div()
                    .id("new-context-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(gpui::black().opacity(0.45))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.ai_panel.new_context_modal = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .id("new-context-modal")
                            .w(px(400.0))
                            .p_4()
                            .rounded_lg()
                            .bg(bg)
                            .border_1()
                            .border_color(border)
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(fg)
                                    .child("Create AI Context Folder"),
                            )
                            .child(div().flex().flex_wrap().gap_1().children(
                                roots.iter().enumerate().map(|(idx, r)| {
                                    let label = Path::new(&r.path)
                                        .file_name()
                                        .and_then(|s| s.to_str())
                                        .unwrap_or(&r.path)
                                        .to_string();
                                    let active = idx == root_idx;
                                    div()
                                        .id(("new-ctx-root", idx))
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(chip_bg(fg, active, accent))
                                        .text_xs()
                                        .text_color(fg)
                                        .child(label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let text = this
                                                .ai_panel
                                                .new_context_modal
                                                .as_ref()
                                                .map(|m| m.name.clone())
                                                .unwrap_or_default();
                                            if let Some(m) = &mut this.ai_panel.new_context_modal {
                                                m.root_index = idx;
                                            }
                                            this.revalidate_new_context_modal(&text, cx);
                                        }))
                                }),
                            ))
                            .child(modal.name_input.clone())
                            .when(
                                roots.get(root_idx).is_some_and(|r| r.hub_mode)
                                    && !modal.name.trim().is_empty()
                                    && !modal.name.trim().ends_with("-Hub"),
                                |d| {
                                    d.child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(muted)
                                            .child("Tip: Multi-repo hubs typically end with -Hub"),
                                    )
                                },
                            )
                            .when_some(modal.error.as_ref(), |d, err| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .text_color(self.scheme.admin.to_hsla())
                                        .child(err.clone()),
                                )
                            })
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("new-ctx-git")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(chip_bg(fg, init_git, accent))
                                            .text_xs()
                                            .text_color(fg)
                                            .child("git init")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(m) =
                                                    &mut this.ai_panel.new_context_modal
                                                {
                                                    m.init_git = !m.init_git;
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("new-ctx-agents")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(chip_bg(fg, create_agents, accent))
                                            .text_xs()
                                            .text_color(fg)
                                            .child("AGENTS.md")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(m) =
                                                    &mut this.ai_panel.new_context_modal
                                                {
                                                    m.create_agents_md = !m.create_agents_md;
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("new-ctx-context")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(chip_bg(fg, create_ctx, accent))
                                            .text_xs()
                                            .text_color(fg)
                                            .child("CONTEXT.md")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(m) =
                                                    &mut this.ai_panel.new_context_modal
                                                {
                                                    m.create_context_md = !m.create_context_md;
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("new-ctx-cancel")
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(fg.opacity(0.10))
                                            .text_xs()
                                            .text_color(fg)
                                            .child("Cancel")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.ai_panel.new_context_modal = None;
                                                this.focus_active_terminal(window, cx);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id("new-ctx-create")
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .when(valid, |d| d.cursor_pointer())
                                            .bg(if valid { accent_hsla } else { fg.opacity(0.10) })
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(if valid { gpui::white() } else { muted })
                                            .child("Create & Select")
                                            .when(valid, |d| {
                                                d.on_click(cx.listener(|this, _, window, cx| {
                                                    this.submit_new_context_modal(window, cx);
                                                }))
                                            }),
                                    ),
                            ),
                    )
                    .into_any_element(),
            );
        }

        if let Some(doc) = &self.ai_panel.doc_drawer {
            let file_to_open = doc.file_path.clone();
            out.push(
                div()
                    .id("doc-drawer-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(gpui::black().opacity(0.45))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.ai_panel.doc_drawer = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .id("doc-drawer-modal")
                            .w(px(560.0))
                            .max_h(px(520.0))
                            .p_4()
                            .rounded_lg()
                            .bg(bg)
                            .border_1()
                            .border_color(border)
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(fg)
                                            .child(format!(
                                                "{} · {}",
                                                doc.context_name,
                                                doc.kind.filename()
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id("doc-open-external")
                                                    .px_2p5()
                                                    .py_1()
                                                    .rounded_md()
                                                    .cursor_pointer()
                                                    .bg(accent_hsla.opacity(0.24))
                                                    .text_xs()
                                                    .text_color(fg)
                                                    .child("Open in Editor")
                                                    .on_click(move |_, _, _| {
                                                        let _ = open::that_detached(&file_to_open);
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .id("doc-close-btn")
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_md()
                                                    .cursor_pointer()
                                                    .bg(fg.opacity(0.10))
                                                    .text_xs()
                                                    .text_color(fg)
                                                    .child("Close")
                                                    .on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.ai_panel.doc_drawer = None;
                                                            this.focus_active_terminal(window, cx);
                                                            cx.notify();
                                                        },
                                                    )),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("doc-content-scroll")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .p_3()
                                    .rounded_md()
                                    .bg(card)
                                    .border_1()
                                    .border_color(border)
                                    .text_xs()
                                    .text_color(fg)
                                    .child(doc.content.clone()),
                            ),
                    )
                    .into_any_element(),
            );
        }

        out
    }
}

fn subtopic_collapse_key(context_id: &str, topic: &str) -> String {
    format!("{context_id}::{}", topic.trim().to_ascii_lowercase())
}

fn subtopic_dom_slug(topic: &str) -> String {
    let mut slug = String::with_capacity(topic.len());
    let mut prev_dash = false;
    for ch in topic.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "topic".to_string()
    } else {
        slug
    }
}

fn activity_sort_rank(activity: AgentActivity) -> u8 {
    match activity {
        AgentActivity::Working => 0,
        AgentActivity::Waiting => 1,
        AgentActivity::Error => 2,
        AgentActivity::Done => 3,
        AgentActivity::Idle => 4,
    }
}

fn matches_session_query(
    title: &str,
    subtopic: Option<&str>,
    agent_profile: Option<AgentProfile>,
    q_lower: &str,
) -> bool {
    title.to_ascii_lowercase().contains(q_lower)
        || subtopic.is_some_and(|t| t.to_ascii_lowercase().contains(q_lower))
        || agent_profile.is_some_and(|a| a.label().to_ascii_lowercase().contains(q_lower))
}

struct SubtopicBucket {
    label: Option<String>,
    live: Vec<SidebarSessionItem>,
    dormant: Vec<WorkspaceSessionRecord>,
}

fn group_sessions_by_subtopic(
    live: Vec<SidebarSessionItem>,
    dormant: Vec<WorkspaceSessionRecord>,
) -> Vec<SubtopicBucket> {
    use std::collections::HashMap;

    let mut ungrouped = SubtopicBucket {
        label: None,
        live: Vec::new(),
        dormant: Vec::new(),
    };
    let mut by_key: HashMap<String, SubtopicBucket> = HashMap::new();

    for item in live {
        if let Some(topic) = normalize_subtopic(item.subtopic.as_deref()) {
            let key = topic.to_ascii_lowercase();
            let entry = by_key.entry(key).or_insert_with(|| SubtopicBucket {
                label: Some(topic),
                live: Vec::new(),
                dormant: Vec::new(),
            });
            entry.live.push(item);
        } else {
            ungrouped.live.push(item);
        }
    }

    for rec in dormant {
        if let Some(topic) = normalize_subtopic(rec.subtopic.as_deref()) {
            let key = topic.to_ascii_lowercase();
            let entry = by_key.entry(key).or_insert_with(|| SubtopicBucket {
                label: Some(topic),
                live: Vec::new(),
                dormant: Vec::new(),
            });
            entry.dormant.push(rec);
        } else {
            ungrouped.dormant.push(rec);
        }
    }

    let mut named: Vec<SubtopicBucket> = by_key.into_values().collect();
    named.sort_by_key(|b| b.label.as_deref().unwrap_or_default().to_ascii_lowercase());

    let mut out = Vec::new();
    if !ungrouped.live.is_empty() || !ungrouped.dormant.is_empty() {
        out.push(ungrouped);
    }
    out.extend(named);
    out
}

#[cfg(test)]
mod e2e_tests {
    use super::*;
    use crate::ai_contexts::ContextRoot;
    use crate::app_state::{AppState, register_keybindings};
    use gpui::VisualTestContext;
    use std::fs;
    use std::time::Duration;

    fn temp_e2e_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "velocitty-e2e-{}-{}-{}",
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

    #[cfg(target_os = "macos")]
    const KEY_NEW_TAB: &str = "cmd-t";
    #[cfg(not(target_os = "macos"))]
    const KEY_NEW_TAB: &str = "ctrl-shift-t";
    #[cfg(target_os = "macos")]
    const KEY_SKILL_LAUNCHER: &str = "cmd-shift-s";
    #[cfg(not(target_os = "macos"))]
    const KEY_SKILL_LAUNCHER: &str = "ctrl-shift-s";
    #[cfg(target_os = "macos")]
    const KEY_TOGGLE_SIDEBAR: &str = "cmd-b";
    #[cfg(not(target_os = "macos"))]
    const KEY_TOGGLE_SIDEBAR: &str = "ctrl-shift-b";
    #[cfg(target_os = "macos")]
    const KEY_CLOSE_TAB: &str = "cmd-w";
    #[cfg(not(target_os = "macos"))]
    const KEY_CLOSE_TAB: &str = "ctrl-shift-w";

    #[gpui::test]
    async fn e2e_sidebar_contexts_session_filtering_and_skill_launcher_no_gatilho(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = temp_e2e_dir("ui-flow");
        let root = dir.join("Workspace");
        fs::create_dir_all(root.join("DevOps-Hub/repos/gitops-cluster/.git")).unwrap();
        fs::write(
            root.join("DevOps-Hub/repos/gitops-cluster/.git/HEAD"),
            "ref: refs/heads/main\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("Infra-Hub")).unwrap();
        fs::create_dir_all(root.join("Shared-Hub/skills/log-inspector")).unwrap();
        fs::write(
            root.join("Shared-Hub/skills/log-inspector/SKILL.md"),
            "---\nname: log-inspector\ndescription: Query cluster logs\n---\n# Logs\n",
        )
        .unwrap();

        cx.update(|cx| {
            let mut state = AppState::new();
            state.settings.shell = "/bin/sh".to_string();
            state.ai_context_config.roots = vec![ContextRoot {
                path: root.to_string_lossy().into_owned(),
                hub_mode: true,
                enabled: true,
                kind: RootKind::Scan,
            }];
            state.ai_context_config.selected_agent_profile = AgentProfile::Agy;
            state.ai_context_config.sidebar_open = true;
            state.cli_agent_override = None;
            state.custom_tabs.entries.clear();
            cx.set_global(state);
            register_keybindings(cx);
        });

        let window = cx.add_window(|window, cx| {
            let mut win = TermWindow::new(1, window, cx);
            win.open_initial_tab(
                None,
                Some(dir.to_string_lossy().into_owned()),
                None,
                window,
                cx,
            );
            win
        });

        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();
        vcx.executor().advance_clock(Duration::from_millis(50));
        vcx.run_until_parked();

        // 1. Verify Workspace hubs were discovered asynchronously and skills scan is deferred by default
        window
            .read_with(&vcx, |win, _| {
                let names: Vec<&str> = win
                    .ai_panel
                    .catalog
                    .contexts
                    .iter()
                    .map(|c| c.name.as_str())
                    .collect();
                assert!(names.contains(&"DevOps-Hub"), "contexts={names:?}");
                assert!(names.contains(&"Infra-Hub"), "contexts={names:?}");
                assert!(
                    win.ai_panel.skills.is_empty(),
                    "skills scan must be deferred while show_skills_sidebar is false"
                );
            })
            .unwrap();
        assert!(
            vcx.debug_bounds("sidebar-section-skills").is_none(),
            "Skills section must be hidden by default"
        );

        // 2. Select DevOps-Hub -> verify Empty-Context Panel (0 tabs in DevOps-Hub, 1 global tab remains)
        window
            .update(&mut vcx, |win, window, cx| {
                win.select_ai_context(Some("workspace:devops-hub".to_string()), window, cx);
                assert!(win.visible_tab_indices(cx).is_empty());
                assert!(win.visible_current_tab(cx).is_none());
                assert_eq!(win.tabs.len(), 1);
            })
            .unwrap();

        // 3. Create a new tab while DevOps-Hub is active -> inherits DevOps-Hub context
        vcx.simulate_keystrokes(KEY_NEW_TAB);
        vcx.run_until_parked();
        window
            .update(&mut vcx, |win, _, cx| {
                assert_eq!(win.tabs.len(), 2);
                assert_eq!(win.visible_tab_indices(cx), vec![1]);
                assert_eq!(
                    win.visible_current_tab(cx)
                        .unwrap()
                        .read(cx)
                        .ai_context_id
                        .as_deref(),
                    Some("workspace:devops-hub")
                );
            })
            .unwrap();

        // 4. Click Infra-Hub via open_or_focus_ai_context -> auto-launches chosen AI (agy) in Infra-Hub,
        // clicking again focuses without duplicating, then closing it returns to Empty-Context Panel
        window
            .update(&mut vcx, |win, window, cx| {
                win.open_or_focus_ai_context("workspace:infra-hub".to_string(), window, cx);
                assert_eq!(win.visible_tab_indices(cx).len(), 1);
                let infra_tab = win.visible_current_tab(cx).unwrap().read(cx);
                assert_eq!(infra_tab.last_cwd, root.join("Infra-Hub").to_string_lossy());
                assert_eq!(infra_tab.pending_command.as_deref(), Some("agy"));
                assert!(infra_tab.pending_command_submit);

                // Calling again must focus existing session without opening a duplicate tab
                win.open_or_focus_ai_context("workspace:infra-hub".to_string(), window, cx);
                assert_eq!(win.visible_tab_indices(cx).len(), 1);

                let close_idx = win.visible_tab_indices(cx)[0];
                win.request_close_tab(close_idx, window, cx);
            })
            .unwrap();
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, cx| {
                assert_eq!(win.tabs.len(), 2);
                assert_eq!(
                    win.ai_panel.selected_context_id.as_deref(),
                    Some("workspace:infra-hub")
                );
                assert!(win.visible_tab_indices(cx).is_empty());
            })
            .unwrap();

        // 5. Switch back to DevOps-Hub and press Cmd+Shift+S -> Skill Launcher opens, Tab cycles agy -> claude -> copilot, filter "inspector", Enter opens AI + arms editable draft
        window
            .update(&mut vcx, |win, window, cx| {
                win.select_ai_context(Some("workspace:devops-hub".to_string()), window, cx);
            })
            .unwrap();
        vcx.simulate_keystrokes(KEY_SKILL_LAUNCHER);
        vcx.run_until_parked();
        vcx.executor().advance_clock(Duration::from_millis(50));
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert!(
                    win.ai_panel.skill_launcher.is_some(),
                    "Cmd+Shift+S must open Skill Launcher"
                );
                assert!(
                    win.ai_panel
                        .skills
                        .iter()
                        .any(|s| s.name == "log-inspector"),
                    "opening Skill Launcher must scan skills on demand"
                );
                assert_eq!(win.ai_panel.selected_agent, AgentProfile::Agy);
            })
            .unwrap();

        // Cycle AI: agy -> claude -> copilot
        vcx.simulate_keystrokes("tab tab");
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert_eq!(win.ai_panel.selected_agent, AgentProfile::Copilot);
            })
            .unwrap();

        // Filter skill and press Enter -> opens Copilot immediately and arms editable draft
        vcx.simulate_input("inspector");
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();

        window
            .read_with(&vcx, |win, cx| {
                assert!(
                    win.ai_panel.skill_launcher.is_none(),
                    "Enter must close Skill Launcher"
                );
                let active = win.visible_current_tab(cx).expect("skill tab active");
                let t = active.read(cx);
                assert_eq!(t.ai_context_id.as_deref(), Some("workspace:devops-hub"));
                assert!(
                    t.title.contains("log-inspector") || t.window_title.contains("log-inspector"),
                    "tab title should identify launched skill: title={}, win_title={}",
                    t.title,
                    t.window_title
                );
                assert!(
                    t.pending_command_submit,
                    "Enter must launch AI immediately (submit=true)"
                );
                let draft = t
                    .pending_draft
                    .as_deref()
                    .expect("Enter must arm skill message as editable draft");
                assert!(draft.contains("log-inspector"));
                assert!(draft.ends_with(": "));
            })
            .unwrap();

        // 5b. Verify Shift+Enter runs inline prompt immediately without pending_draft
        vcx.simulate_keystrokes(KEY_SKILL_LAUNCHER);
        vcx.run_until_parked();
        vcx.simulate_input("inspector");
        vcx.simulate_keystrokes("shift-enter");
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, cx| {
                let active = win
                    .visible_current_tab(cx)
                    .expect("immediate skill tab active");
                let t = active.read(cx);
                assert!(
                    t.pending_command_submit,
                    "Shift+Enter must run AI immediately (submit=true)"
                );
                assert!(
                    t.pending_draft.is_none(),
                    "Shift+Enter must NOT arm a separate draft"
                );
                assert_eq!(t.ai_context_id.as_deref(), Some("workspace:devops-hub"));
            })
            .unwrap();

        // 6. Verify real TermTab PTY draft injection after TUI sets ALT_SCREEN + BRACKETED_PASTE
        let devops_cwd = root.join("DevOps-Hub").to_string_lossy().into_owned();
        let draft_tab_id = window
            .update(&mut vcx, |win, window, cx| {
                win.open_ai_context_tab_in_window(
                    "workspace:devops-hub".to_string(),
                    "Draft Probe".to_string(),
                    None,
                    &devops_cwd,
                    Some("printf '\\033[?1049h\\033[?2004h'; exec cat".to_string()),
                    true,
                    Some("Use the skill log-inspector: ".to_string()),
                    window,
                    cx,
                );
                win.tabs.last().unwrap().read(cx).id
            })
            .unwrap();

        let pty_deadline = std::time::Instant::now() + Duration::from_secs(8);
        let mut last_grid = String::new();
        let mut debug_state = String::new();
        let mut draft_delivered = false;
        while std::time::Instant::now() < pty_deadline {
            vcx.executor().advance_clock(Duration::from_millis(80));
            vcx.run_until_parked();
            window
                .read_with(&vcx, |win, cx| {
                    if let Some(tab) = win.tabs.iter().find(|t| t.read(cx).id == draft_tab_id) {
                        let t = tab.read(cx);
                        last_grid = t.backend.rows_text(
                            alacritty_terminal::index::Line(0),
                            alacritty_terminal::index::Line(24),
                        );
                        debug_state = format!(
                            "mode={:?} session={:?} used={} pending_cmd={:?} pending_draft={:?} activity={:?} shell_exited={}",
                            t.backend.mode(),
                            t.session_state,
                            t.used,
                            t.pending_command,
                            t.pending_draft,
                            t.activity,
                            t.shell_exited
                        );
                        if t.pending_draft.is_none()
                            && last_grid.contains("Use the skill log-inspector:")
                        {
                            draft_delivered = true;
                        }
                    } else {
                        debug_state = format!("tab_missing tabs_len={}", win.tabs.len());
                    }
                })
                .unwrap();
            if draft_delivered {
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        assert!(
            draft_delivered,
            "expected bracketed-paste draft to appear in real PTY TUI grid without pressing Enter ({debug_state}); got:\n{last_grid}"
        );

        // Close the temporary draft probe tab so session list stays clean for step 8
        window
            .update(&mut vcx, |win, window, cx| {
                if let Some(idx) = win.tabs.iter().position(|t| t.read(cx).id == draft_tab_id) {
                    win.request_close_tab(idx, window, cx);
                }
            })
            .unwrap();
        vcx.run_until_parked();

        // 7. Test + New Context modal end-to-end (create folder + AGENTS.md + git init)
        window
            .update(&mut vcx, |win, window, cx| {
                win.open_new_context_modal(window, cx);
            })
            .unwrap();
        vcx.run_until_parked();
        vcx.simulate_input("New-Ai-Hub");
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        std::thread::sleep(Duration::from_millis(250));
        vcx.run_until_parked();

        assert!(root.join("New-Ai-Hub/AGENTS.md").is_file());
        assert!(root.join("New-Ai-Hub/.git").is_dir());

        // 8. Exercise real mouse clicks via VisualTestContext debug_bounds & verify tabs.json guard
        vcx.refresh().unwrap();
        vcx.run_until_parked();

        // Click sidebar-agent-claude
        let claude_bounds = vcx
            .debug_bounds("sidebar-agent-claude")
            .expect("sidebar-agent-claude bounds");
        vcx.simulate_click(claude_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert_eq!(win.ai_panel.selected_agent, AgentProfile::Claude);
            })
            .unwrap();

        // Click sidebar-agent-copilot
        let copilot_bounds = vcx
            .debug_bounds("sidebar-agent-copilot")
            .expect("sidebar-agent-copilot bounds");
        vcx.simulate_click(copilot_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert_eq!(win.ai_panel.selected_agent, AgentProfile::Copilot);
            })
            .unwrap();

        // Verify Skills section is hidden by default and Skill Launcher scans on demand
        assert!(
            vcx.debug_bounds("sidebar-section-skills").is_none(),
            "Skills section must be hidden by default"
        );
        window
            .update(&mut vcx, |win, window, cx| {
                win.open_skill_launcher(window, cx);
            })
            .unwrap();
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert!(win.ai_panel.skill_launcher.is_some());
            })
            .unwrap();
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();

        // Enable Skills sidebar in Settings -> section appears and scans on demand
        window
            .update(&mut vcx, |win, _, cx| {
                cx.global_mut::<AppState>().settings.show_skills_sidebar = true;
                win.on_settings_updated(cx);
            })
            .unwrap();
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        // Click sidebar-skill-launcher-btn -> opens Skill Launcher, Escape closes it
        let launcher_btn_bounds = vcx
            .debug_bounds("sidebar-skill-launcher-btn")
            .expect("sidebar-skill-launcher-btn bounds");
        vcx.simulate_click(launcher_btn_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert!(win.ai_panel.skill_launcher.is_some());
            })
            .unwrap();
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();

        // Click sidebar-section-skills twice -> collapses and re-expands Skills section
        let skills_hdr_bounds = vcx
            .debug_bounds("sidebar-section-skills")
            .expect("sidebar-section-skills bounds");
        vcx.simulate_click(skills_hdr_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert!(!win.ai_panel.skills_section_open);
            })
            .unwrap();
        vcx.refresh().unwrap();
        let skills_hdr_bounds = vcx
            .debug_bounds("sidebar-section-skills")
            .expect("sidebar-section-skills bounds after collapse");
        vcx.simulate_click(skills_hdr_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert!(win.ai_panel.skills_section_open);
            })
            .unwrap();

        // Click sidebar-clear-context-filter -> verify context filter actually filters rendered rows,
        // and clearing restores all unpinned session rows.
        let (active_ctx_id, matching_open_ids, other_open_ids) = window
            .read_with(&vcx, |win, cx| {
                let active_ctx_id = win
                    .ai_panel
                    .selected_context_id
                    .clone()
                    .expect("expected active context filter before clearing");
                let mut matching = Vec::new();
                let mut other = Vec::new();
                for t in &win.tabs {
                    let tr = t.read(cx);
                    if tr.pinned {
                        continue;
                    }
                    if tr.ai_context_id.as_deref() == Some(active_ctx_id.as_str()) {
                        matching.push(tr.id);
                    } else {
                        other.push(tr.id);
                    }
                }
                (active_ctx_id, matching, other)
            })
            .unwrap();
        assert!(
            !matching_open_ids.is_empty(),
            "expected at least one open tab in filtered context {active_ctx_id}"
        );
        for tid in &matching_open_ids {
            let sel: &'static str = Box::leak(format!("sidebar-session-{tid}").into_boxed_str());
            assert!(
                vcx.debug_bounds(sel).is_some(),
                "matching tab {tid} must be visible while filtered to {active_ctx_id}"
            );
        }
        for tid in &other_open_ids {
            let sel: &'static str = Box::leak(format!("sidebar-session-{tid}").into_boxed_str());
            assert!(
                vcx.debug_bounds(sel).is_none(),
                "non-matching tab {tid} must be hidden while filtered to {active_ctx_id}"
            );
        }

        let clear_bounds = vcx
            .debug_bounds("sidebar-clear-context-filter")
            .expect("sidebar-clear-context-filter bounds");
        vcx.simulate_click(clear_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        for tid in matching_open_ids.iter().chain(other_open_ids.iter()) {
            let sel: &'static str = Box::leak(format!("sidebar-session-{tid}").into_boxed_str());
            assert!(
                vcx.debug_bounds(sel).is_some(),
                "tab {tid} must be visible after clearing context filter"
            );
        }

        let (first_tab_id, last_tab_id, tab_count_before_close) = window
            .read_with(&vcx, |win, cx| {
                assert!(win.ai_panel.selected_context_id.is_none());
                (
                    win.tabs.first().unwrap().read(cx).id,
                    win.tabs.last().unwrap().read(cx).id,
                    win.tabs.len(),
                )
            })
            .unwrap();

        // Click first session in OPEN SESSIONS -> switches active tab in sidebar
        let sess0_selector: &'static str =
            Box::leak(format!("sidebar-session-{first_tab_id}").into_boxed_str());
        let sess0_bounds = vcx
            .debug_bounds(sess0_selector)
            .expect("first open session bounds in sidebar");
        vcx.simulate_click(sess0_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, cx| {
                assert_eq!(
                    win.visible_current_tab(cx).unwrap().read(cx).id,
                    first_tab_id
                );
            })
            .unwrap();

        // Click × close button on last session in OPEN SESSIONS -> closes that tab
        vcx.refresh().unwrap();
        let close_selector: &'static str =
            Box::leak(format!("sidebar-session-close-{last_tab_id}").into_boxed_str());
        let close_bounds = vcx
            .debug_bounds(close_selector)
            .expect("last open session close button bounds");
        vcx.simulate_click(close_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert_eq!(win.tabs.len(), tab_count_before_close - 1);
            })
            .unwrap();

        // 8b. Agent-Deck workflow: spawn additional parallel session via context `+`, pin, rename, color Green, collapse/expand tree
        vcx.refresh().unwrap();
        let devops_plus_bounds = vcx
            .debug_bounds("ctx-plus-workspace:devops-hub")
            .expect("ctx-plus-workspace:devops-hub bounds");
        vcx.simulate_click(devops_plus_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();

        let (devops_sess_count, parallel_tab_id) = window
            .read_with(&vcx, |win, cx| {
                let matching: Vec<u64> = win
                    .tabs
                    .iter()
                    .filter_map(|t| {
                        let tab = t.read(cx);
                        (tab.ai_context_id.as_deref() == Some("workspace:devops-hub"))
                            .then_some(tab.id)
                    })
                    .collect();
                (matching.len(), *matching.last().unwrap())
            })
            .unwrap();
        assert!(
            devops_sess_count >= 2,
            "clicking + on DevOps-Hub must allow multiple parallel sessions (got {devops_sess_count})"
        );

        // Collapse Skills temporarily so nested tree buttons sit well within viewport bounds
        vcx.refresh().unwrap();
        let skills_hdr_bounds = vcx
            .debug_bounds("sidebar-section-skills")
            .expect("skills header bounds");
        vcx.simulate_click(skills_hdr_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        // Pin the parallel session via sidebar star button -> moves OUT of Open and INTO Pinned tab
        let pin_selector: &'static str =
            Box::leak(format!("sidebar-session-pin-{parallel_tab_id}").into_boxed_str());
        let pin_bounds = vcx
            .debug_bounds(pin_selector)
            .expect("sidebar-session-pin bounds");
        vcx.simulate_click(pin_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        let sess_selector: &'static str =
            Box::leak(format!("sidebar-session-{parallel_tab_id}").into_boxed_str());
        assert!(
            vcx.debug_bounds(sess_selector).is_none(),
            "pinned session must leave Open tab immediately (no duplicates)"
        );
        let pinned_tab_bounds = vcx
            .debug_bounds("sidebar-tab-pinned")
            .expect("sidebar-tab-pinned bounds");
        vcx.simulate_click(pinned_tab_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        assert!(
            vcx.debug_bounds(sess_selector).is_some(),
            "pinned session must appear inside Pinned tab"
        );
        window
            .read_with(&vcx, |win, cx| {
                let tab = win
                    .tabs
                    .iter()
                    .find(|t| t.read(cx).id == parallel_tab_id)
                    .unwrap()
                    .read(cx);
                assert!(tab.pinned);
            })
            .unwrap();

        // Edit session via ✎ button -> rename + set Green color swatch (no tabs.json pollution)
        let edit_selector: &'static str =
            Box::leak(format!("sidebar-session-edit-{parallel_tab_id}").into_boxed_str());
        let edit_bounds = vcx
            .debug_bounds(edit_selector)
            .expect("sidebar-session-edit bounds");
        vcx.simulate_click(edit_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        assert!(vcx.debug_bounds("customize-popover").is_some());

        vcx.simulate_input(" Worker");
        let green_bounds = vcx
            .debug_bounds("cust-swatch-green")
            .expect("cust-swatch-green bounds");
        vcx.simulate_click(green_bounds.center(), gpui::Modifiers::none());
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        window
            .read_with(&vcx, |win, cx| {
                let tab = win
                    .tabs
                    .iter()
                    .find(|t| t.read(cx).id == parallel_tab_id)
                    .unwrap()
                    .read(cx);
                assert!(
                    tab.title.contains("Worker"),
                    "renamed tab title should contain 'Worker', got {}",
                    tab.title
                );
                assert_eq!(tab.custom_color, Some(CustomColor::Green));
                assert!(cx.global::<AppState>().custom_tabs.entries.is_empty());
            })
            .unwrap();

        // Clear context filter chip restores unfiltered view; clicking context toggles filter back on
        let clear_bounds = vcx
            .debug_bounds("sidebar-clear-context-filter")
            .expect("sidebar-clear-context-filter bounds");
        vcx.simulate_click(clear_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        window
            .read_with(&vcx, |win, _| {
                assert!(win.ai_panel.selected_context_id.is_none());
            })
            .unwrap();

        let devops_row_bounds = vcx
            .debug_bounds("ctx-row-workspace:devops-hub")
            .expect("ctx-row-workspace:devops-hub bounds");
        vcx.simulate_click(devops_row_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        window
            .read_with(&vcx, |win, _| {
                assert_eq!(
                    win.ai_panel.selected_context_id.as_deref(),
                    Some("workspace:devops-hub")
                );
            })
            .unwrap();

        // Re-expand Skills section for step 9
        let skills_hdr_bounds = vcx
            .debug_bounds("sidebar-section-skills")
            .expect("skills header bounds to restore");
        vcx.simulate_click(skills_hdr_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();

        // Verify save_tab_customization on a Context Session never pollutes CustomTabsStore (tabs.json)
        window
            .update(&mut vcx, |win, _, cx| {
                let ctx_tab_id = win
                    .tabs
                    .iter()
                    .find(|t| t.read(cx).ai_context_id.is_some())
                    .map(|t| t.read(cx).id)
                    .expect("at least one context tab");
                win.save_tab_customization(ctx_tab_id, cx);
                assert!(cx.global::<AppState>().custom_tabs.entries.is_empty());
            })
            .unwrap();

        // 9. Toggle docked sidebar with Cmd+B (hide & restore) and verify tabs.json was never polluted
        vcx.simulate_keystrokes(KEY_TOGGLE_SIDEBAR);
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        window
            .read_with(&vcx, |win, cx| {
                assert!(!win.ai_panel.sidebar_open);
                assert!(cx.global::<AppState>().custom_tabs.entries.is_empty());
            })
            .unwrap();
        assert!(vcx.debug_bounds("sidebar-section-skills").is_none());

        vcx.simulate_keystrokes(KEY_TOGGLE_SIDEBAR);
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        window
            .read_with(&vcx, |win, _| {
                assert!(win.ai_panel.sidebar_open);
            })
            .unwrap();
        assert!(vcx.debug_bounds("sidebar-section-skills").is_some());

        // 10. Canvas tab bar stays visible inside terminal canvas, clean shell >_, V/H split panes & Hub-grouped Overview
        assert!(
            vcx.debug_bounds("tab-bar").is_some(),
            "canvas-local tab-bar must remain visible even while sidebar is docked"
        );

        let shell_btn_bounds = vcx
            .debug_bounds("canvas-new-shell-btn")
            .expect("canvas-new-shell-btn bounds");
        let tabs_before_shell = window.read_with(&vcx, |win, _| win.tabs.len()).unwrap();
        vcx.simulate_click(shell_btn_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        let split_tab_id = window
            .read_with(&vcx, |win, cx| {
                assert_eq!(win.tabs.len(), tabs_before_shell + 1);
                let active = win.visible_current_tab(cx).unwrap();
                let t = active.read(cx);
                assert!(t.pending_command.is_none());
                assert!(t.pending_draft.is_none());
                t.id
            })
            .unwrap();

        let split_v_bounds = vcx
            .debug_bounds("canvas-split-v-btn")
            .expect("canvas-split-v-btn bounds");
        vcx.simulate_click(split_v_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        let split_h_bounds = vcx
            .debug_bounds("canvas-split-h-btn")
            .expect("canvas-split-h-btn bounds");
        vcx.simulate_click(split_h_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        window
            .read_with(&vcx, |win, _| {
                assert_eq!(win.pane_count_for_tab(split_tab_id), 3);
            })
            .unwrap();

        // Cmd+W closes individual split panes before closing the tab
        vcx.simulate_keystrokes(KEY_CLOSE_TAB);
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert_eq!(win.pane_count_for_tab(split_tab_id), 2);
            })
            .unwrap();
        vcx.simulate_keystrokes(KEY_CLOSE_TAB);
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, _| {
                assert_eq!(win.pane_count_for_tab(split_tab_id), 1);
            })
            .unwrap();

        // Overview grid groups cards by Hub/project
        window
            .update(&mut vcx, |win, window, cx| {
                win.toggle_overview(window, cx);
            })
            .unwrap();
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        assert!(vcx.debug_bounds("tab-overview").is_some());
        assert!(vcx.debug_bounds("ov-hub-workspace:devops-hub").is_some());

        window
            .update(&mut vcx, |win, window, cx| {
                win.toggle_overview(window, cx);
            })
            .unwrap();
        vcx.run_until_parked();

        // Quick clean terminal button (>_ ) directly on a Hub row opens clean shell in that Hub
        vcx.refresh().unwrap();
        let hub_shell_bounds = vcx
            .debug_bounds("ctx-shell-workspace:devops-hub")
            .expect("ctx-shell-workspace:devops-hub bounds");
        vcx.simulate_click(hub_shell_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, cx| {
                let active = win.visible_current_tab(cx).unwrap().read(cx);
                assert_eq!(
                    active.ai_context_id.as_deref(),
                    Some("workspace:devops-hub")
                );
                assert!(active.pending_command.is_none());
            })
            .unwrap();

        // Detach active tab into a pure TTY-only window while keeping main Context window intact
        vcx.refresh().unwrap();
        let detach_bounds = vcx
            .debug_bounds("canvas-detach-tty-btn")
            .expect("canvas-detach-tty-btn bounds");
        let tabs_before_detach = window.read_with(&vcx, |win, _| win.tabs.len()).unwrap();
        vcx.simulate_click(detach_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        let tabs_after_detach = window.read_with(&vcx, |win, _| win.tabs.len()).unwrap();
        assert_eq!(tabs_after_detach, tabs_before_detach - 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    async fn text_input_select_all_does_not_leak_to_terminal(cx: &mut gpui::TestAppContext) {
        #[cfg(target_os = "macos")]
        const KEY_SELECT_ALL: &str = "cmd-a";
        #[cfg(not(target_os = "macos"))]
        const KEY_SELECT_ALL: &str = "ctrl-a";

        cx.executor().allow_parking();
        let dir = temp_e2e_dir("input-select-all");
        cx.update(|cx| {
            let mut state = AppState::new();
            state.settings.shell = "/bin/sh".to_string();
            state.ai_context_config.roots.clear();
            state.ai_context_config.sidebar_open = true;
            state.custom_tabs.entries.clear();
            cx.set_global(state);
            register_keybindings(cx);
        });

        let window = cx.add_window(|window, cx| {
            let mut win = TermWindow::new(1, window, cx);
            win.open_initial_tab(
                None,
                Some(dir.to_string_lossy().into_owned()),
                None,
                window,
                cx,
            );
            win
        });

        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();

        window
            .update(&mut vcx, |win, window, cx| {
                let fh = win.ai_panel.context_search.read(cx).focus_handle.clone();
                fh.focus(window, cx);
            })
            .unwrap();
        vcx.run_until_parked();

        vcx.simulate_input("cloud");
        vcx.simulate_keystrokes(KEY_SELECT_ALL);
        vcx.run_until_parked();

        window
            .read_with(&vcx, |win, cx| {
                let input = win.ai_panel.context_search.read(cx);
                assert_eq!(input.text, "cloud");
                assert_eq!(
                    input.selected_range,
                    0..5,
                    "Cmd+A / Ctrl+A must select all text inside focused TextInput"
                );
                let tab = win.visible_current_tab(cx).expect("active terminal tab");
                assert_eq!(
                    tab.read(cx).backend.selection_text(),
                    None,
                    "SelectAll in TextInput must not select the background TTY screen"
                );
            })
            .unwrap();

        let _ = fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    async fn workspace_sessions_persist_across_close_group_by_subtopic_resume_and_delete(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = temp_e2e_dir("workspace-sessions");
        let root = dir.join("Workspace");
        let hub_dir = root.join("Cloud-Hub");
        fs::create_dir_all(&hub_dir).unwrap();

        cx.update(|cx| {
            let mut state = AppState::new();
            state.settings.shell = "/bin/sh".to_string();
            state.ai_context_config.roots = vec![ContextRoot {
                path: root.to_string_lossy().into_owned(),
                hub_mode: true,
                enabled: true,
                kind: RootKind::Scan,
            }];
            state.ai_context_config.sidebar_open = true;
            state.custom_tabs.entries.clear();
            cx.set_global(state);
            register_keybindings(cx);
        });

        let window = cx.add_window(|window, cx| {
            let mut win = TermWindow::new(1, window, cx);
            win.open_initial_tab(
                None,
                Some(dir.to_string_lossy().into_owned()),
                None,
                window,
                cx,
            );
            win
        });

        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();
        vcx.run_until_parked();

        let (ctx_id, ctx_path) = window
            .read_with(&vcx, |win, _| {
                let ctx = win
                    .ai_panel
                    .catalog
                    .contexts
                    .iter()
                    .find(|c| c.name == "Cloud-Hub")
                    .expect("Cloud-Hub discovered");
                (ctx.id.clone(), ctx.path.to_string_lossy().into_owned())
            })
            .unwrap();

        // 1. Open two AI sessions inside Cloud-Hub under distinct subtopics.
        let (k8s_ws_id, oidc_ws_id) = window
            .update(&mut vcx, |win, window, cx| {
                win.open_ai_context_tab_with_init(
                    AiContextTabInit {
                        context_id: ctx_id.clone(),
                        title: Some("Ingress Debug".to_string()),
                        color: Some(CustomColor::Blue),
                        command: None,
                        submit: false,
                        draft: None,
                        workspace_session_id: None,
                        agent_profile: Some(AgentProfile::Claude),
                        agent_session_id: Some("claude-sess-k8s-42".to_string()),
                        subtopic: Some("  Kubernetes  ".to_string()),
                        pinned: true,
                        custom_title: Some("Ingress Debug".to_string()),
                    },
                    &ctx_path,
                    window,
                    cx,
                );
                let k8s_ws_id = win
                    .visible_current_tab(cx)
                    .and_then(|t| t.read(cx).workspace_session_id.clone())
                    .expect("k8s workspace session id");

                win.open_ai_context_tab_with_init(
                    AiContextTabInit {
                        context_id: ctx_id.clone(),
                        title: Some("OIDC Flow".to_string()),
                        color: Some(CustomColor::Green),
                        command: None,
                        submit: false,
                        draft: None,
                        workspace_session_id: None,
                        agent_profile: Some(AgentProfile::Claude),
                        agent_session_id: Some("claude-sess-oidc-99".to_string()),
                        subtopic: Some("Auth".to_string()),
                        pinned: true,
                        custom_title: Some("OIDC Flow".to_string()),
                    },
                    &ctx_path,
                    window,
                    cx,
                );
                let oidc_ws_id = win
                    .visible_current_tab(cx)
                    .and_then(|t| t.read(cx).workspace_session_id.clone())
                    .expect("oidc workspace session id");

                (k8s_ws_id, oidc_ws_id)
            })
            .unwrap();
        vcx.run_until_parked();

        // Both sessions must be persisted in AppState.workspace_sessions with normalized subtopics.
        vcx.read(|cx| {
            let store = &cx.global::<AppState>().workspace_sessions;
            let k8s = store.get(&k8s_ws_id).expect("k8s persisted");
            assert_eq!(k8s.subtopic.as_deref(), Some("Kubernetes"));
            assert_eq!(k8s.agent_session_id.as_deref(), Some("claude-sess-k8s-42"));
            let oidc = store.get(&oidc_ws_id).expect("oidc persisted");
            assert_eq!(oidc.subtopic.as_deref(), Some("Auth"));
        });

        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let pinned_tab_bounds = vcx
            .debug_bounds("sidebar-tab-pinned")
            .expect("sidebar-tab-pinned bounds");
        vcx.simulate_click(pinned_tab_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        assert!(
            vcx.debug_bounds(leak(format!("subtopic-hdr-{ctx_id}-kubernetes")))
                .is_some()
        );
        assert!(
            vcx.debug_bounds(leak(format!("subtopic-hdr-{ctx_id}-auth")))
                .is_some()
        );

        // 2. End (close) the Kubernetes live tab and verify history persists as dormant row.
        window
            .update(&mut vcx, |win, window, cx| {
                let idx = win
                    .tabs
                    .iter()
                    .position(|t| t.read(cx).workspace_session_id.as_deref() == Some(&k8s_ws_id))
                    .expect("k8s live tab index");
                win.finalize_close_tab(idx, window, cx);
            })
            .unwrap();
        vcx.run_until_parked();

        window
            .read_with(&vcx, |win, cx| {
                assert!(
                    win.tabs
                        .iter()
                        .all(|t| t.read(cx).workspace_session_id.as_deref() != Some(&k8s_ws_id)),
                    "k8s tab must be closed"
                );
            })
            .unwrap();
        assert!(
            vcx.debug_bounds(leak(format!("sidebar-saved-{k8s_ws_id}")))
                .is_some(),
            "dormant saved session row must remain visible under its Hub/subtopic"
        );

        // 3. Reorganize OIDC session into Kubernetes subtopic.
        window
            .update(&mut vcx, |win, _, cx| {
                let tab_id = win
                    .tabs
                    .iter()
                    .find(|t| t.read(cx).workspace_session_id.as_deref() == Some(&oidc_ws_id))
                    .expect("oidc live tab")
                    .read(cx)
                    .id;
                win.set_session_subtopic(Some(tab_id), None, Some("Kubernetes".to_string()), cx);
            })
            .unwrap();
        vcx.run_until_parked();
        vcx.read(|cx| {
            let oidc = cx
                .global::<AppState>()
                .workspace_sessions
                .get(&oidc_ws_id)
                .expect("oidc record still stored");
            assert_eq!(oidc.subtopic.as_deref(), Some("Kubernetes"));
        });

        // 4. Resume the dormant Kubernetes session in one action.
        window
            .update(&mut vcx, |win, window, cx| {
                win.resume_workspace_session(k8s_ws_id.clone(), false, window, cx);
            })
            .unwrap();
        vcx.run_until_parked();
        window
            .read_with(&vcx, |win, cx| {
                let active = win.visible_current_tab(cx).expect("resumed tab active");
                let tab = active.read(cx);
                assert_eq!(
                    tab.workspace_session_id.as_deref(),
                    Some(k8s_ws_id.as_str())
                );
                assert_eq!(tab.subtopic.as_deref(), Some("Kubernetes"));
                assert_eq!(tab.agent_profile, Some(AgentProfile::Claude));
                assert_eq!(tab.agent_session_id.as_deref(), Some("claude-sess-k8s-42"));
            })
            .unwrap();

        // 5. Permanently delete the session from workspace history.
        window
            .update(&mut vcx, |win, window, cx| {
                win.delete_workspace_session(k8s_ws_id.clone(), window, cx);
            })
            .unwrap();
        vcx.run_until_parked();
        vcx.read(|cx| {
            assert!(
                cx.global::<AppState>()
                    .workspace_sessions
                    .get(&k8s_ws_id)
                    .is_none(),
                "deleted workspace session must be removed from persistent store"
            );
        });
        window
            .read_with(&vcx, |win, cx| {
                assert!(
                    win.tabs
                        .iter()
                        .all(|t| t.read(cx).workspace_session_id.as_deref() != Some(&k8s_ws_id)),
                    "permanently deleted session must also close its live tab"
                );
            })
            .unwrap();

        let _ = fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    async fn e2e_sessions_24h_archive_history_cap_pin_and_pure_shell_filtering(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = temp_e2e_dir("archive-24h");
        let projects = dir.join("Workspace");
        let hub = projects.join("Alpha-Hub");
        fs::create_dir_all(&hub).unwrap();
        fs::write(hub.join("AGENTS.md"), "# Alpha\n").unwrap();

        cx.update(|cx| {
            let mut state = AppState::new();
            state.settings.shell = "/bin/sh".to_string();
            state.ai_context_config.roots = vec![ContextRoot {
                path: projects.to_string_lossy().into_owned(),
                enabled: true,
                hub_mode: true,
                kind: Default::default(),
            }];
            state.ai_context_config.sidebar_open = true;
            state.custom_tabs.entries.clear();
            state.workspace_sessions =
                crate::workspace_sessions::WorkspaceSessionsStore::in_memory();
            cx.set_global(state);
            register_keybindings(cx);
        });

        let window = cx.add_window(|window, cx| {
            let mut win = TermWindow::new(1, window, cx);
            win.open_initial_tab(
                None,
                Some(dir.to_string_lossy().into_owned()),
                None,
                window,
                cx,
            );
            win
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();
        for _ in 0..20 {
            let ready = window
                .read_with(&vcx, |win, _| !win.ai_panel.catalog.contexts.is_empty())
                .unwrap();
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
            vcx.run_until_parked();
        }

        let (ctx_id, ctx_path) = window
            .read_with(&vcx, |win, _| {
                let c = win
                    .ai_panel
                    .catalog
                    .contexts
                    .iter()
                    .find(|c| c.name == "Alpha-Hub")
                    .expect("Alpha-Hub discovered");
                (c.id.clone(), c.path.to_string_lossy().into_owned())
            })
            .unwrap();

        let now = now_ms();
        let stale_ts =
            now.saturating_sub(crate::workspace_sessions::OPEN_SESSION_MAX_AGE_MS + 60_000);

        let (
            pure_shell_id,
            stale_agent_tab_id,
            stale_agent_ws_id,
            pinned_ws_id,
            fresh_tab_id,
            fresh_ws_id,
        ) = window
            .update(&mut vcx, |win, window, cx| {
                // (a) Initial tab is a pure unpinned unrenamed shell -> mark stale
                let pure_shell_id = win.tabs[0].read(cx).id;
                win.tabs[0].update(cx, |t, _| {
                    t.ai_context_id = None;
                    t.agent_profile = None;
                    t.pinned = false;
                    t.custom_title = None;
                    t.set_last_active_at_ms_for_test(stale_ts);
                });

                // (b) Stale unpinned agent tab -> should archive into History
                win.open_ai_context_tab_with_init(
                    AiContextTabInit {
                        context_id: ctx_id.clone(),
                        title: Some("Stale Agent".to_string()),
                        color: Some(CustomColor::Blue),
                        command: None,
                        submit: false,
                        draft: None,
                        workspace_session_id: None,
                        agent_profile: Some(AgentProfile::Claude),
                        agent_session_id: Some("sess-stale-1".to_string()),
                        subtopic: None,
                        pinned: false,
                        custom_title: Some("Stale Agent".to_string()),
                    },
                    &ctx_path,
                    window,
                    cx,
                );
                let stale_agent_tab = win.visible_current_tab(cx).unwrap().clone();
                let (stale_agent_tab_id, stale_agent_ws_id) = stale_agent_tab.update(cx, |t, _| {
                    t.set_last_active_at_ms_for_test(stale_ts);
                    (t.id, t.workspace_session_id.clone().unwrap())
                });

                // (c) Stale pinned agent tab -> must stay LIVE in Pinned
                win.open_ai_context_tab_with_init(
                    AiContextTabInit {
                        context_id: ctx_id.clone(),
                        title: Some("Pinned Agent".to_string()),
                        color: Some(CustomColor::Green),
                        command: None,
                        submit: false,
                        draft: None,
                        workspace_session_id: None,
                        agent_profile: Some(AgentProfile::Claude),
                        agent_session_id: Some("sess-pinned-1".to_string()),
                        subtopic: None,
                        pinned: true,
                        custom_title: Some("Pinned Agent".to_string()),
                    },
                    &ctx_path,
                    window,
                    cx,
                );
                let pinned_tab = win.visible_current_tab(cx).unwrap().clone();
                let pinned_ws_id = pinned_tab.update(cx, |t, _| {
                    t.set_last_active_at_ms_for_test(stale_ts);
                    t.workspace_session_id.clone().unwrap()
                });

                // (d) Fresh active agent tab -> must stay LIVE in Open
                win.open_ai_context_tab_with_init(
                    AiContextTabInit {
                        context_id: ctx_id.clone(),
                        title: Some("Fresh Agent".to_string()),
                        color: Some(CustomColor::Purple),
                        command: None,
                        submit: false,
                        draft: None,
                        workspace_session_id: None,
                        agent_profile: Some(AgentProfile::Claude),
                        agent_session_id: Some("sess-fresh-1".to_string()),
                        subtopic: None,
                        pinned: false,
                        custom_title: Some("Fresh Agent".to_string()),
                    },
                    &ctx_path,
                    window,
                    cx,
                );
                let (fresh_tab_id, fresh_ws_id) = {
                    let tab = win.visible_current_tab(cx).unwrap().read(cx);
                    (tab.id, tab.workspace_session_id.clone().unwrap())
                };
                // Mark active tab stale too -> archive sweep must skip active tab
                win.visible_current_tab(cx)
                    .unwrap()
                    .update(cx, |t, _| t.set_last_active_at_ms_for_test(stale_ts));

                (
                    pure_shell_id,
                    stale_agent_tab_id,
                    stale_agent_ws_id,
                    pinned_ws_id,
                    fresh_tab_id,
                    fresh_ws_id,
                )
            })
            .unwrap();

        // Register this window in AppState.windows (just like the real app) so
        // collect_all_live_workspace_session_ids must skip self without double_lease_panic.
        let self_weak = window.entity(&vcx).expect("window entity").downgrade();
        vcx.update(|_, cx| {
            cx.global_mut::<AppState>().windows.push(self_weak);
        });

        // Trigger 24h auto-archive sweep
        let archived = window
            .update(&mut vcx, |win, window, cx| {
                win.archive_stale_tabs_at(now, window, cx)
            })
            .unwrap();
        assert_eq!(
            archived, 2,
            "stale pure shell and stale unpinned agent tab should both be archived"
        );
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        // Verify is_tab_busy / archive_stale_tabs_at skips stale Working, Waiting, and Error tabs
        let busy_tab_id = window
            .update(&mut vcx, |win, window, cx| {
                win.open_ai_context_tab_with_init(
                    AiContextTabInit {
                        context_id: ctx_id.clone(),
                        title: Some("Busy Probe".to_string()),
                        color: Some(CustomColor::Blue),
                        command: None,
                        submit: false,
                        draft: None,
                        workspace_session_id: None,
                        agent_profile: Some(AgentProfile::Claude),
                        agent_session_id: Some("sess-busy-probe".to_string()),
                        subtopic: None,
                        pinned: false,
                        custom_title: Some("Busy Probe".to_string()),
                    },
                    &ctx_path,
                    window,
                    cx,
                );
                let busy_tab = win.visible_current_tab(cx).unwrap().clone();
                let busy_id = busy_tab.update(cx, |t, _| {
                    t.set_last_active_at_ms_for_test(stale_ts);
                    t.id
                });
                // Switch active back to fresh_tab_id so busy_tab is eligible for sweeping
                let fresh_idx = win
                    .tabs
                    .iter()
                    .position(|t| t.read(cx).id == fresh_tab_id)
                    .unwrap();
                win.select_tab(fresh_idx, window, cx);

                for activity in [
                    AgentActivity::Working,
                    AgentActivity::Waiting,
                    AgentActivity::Error,
                ] {
                    busy_tab.update(cx, |t, _| t.activity = activity);
                    assert!(
                        win.is_tab_busy(busy_id, cx),
                        "is_tab_busy must be true for {activity:?}"
                    );
                    assert_eq!(
                        win.archive_stale_tabs_at(now, window, cx),
                        0,
                        "archive_stale_tabs_at must skip stale tab with {activity:?}"
                    );
                }

                busy_tab.update(cx, |t, _| t.activity = AgentActivity::Idle);
                assert!(!win.is_tab_busy(busy_id, cx));
                assert_eq!(
                    win.archive_stale_tabs_at(now, window, cx),
                    1,
                    "archive_stale_tabs_at must archive busy_probe once Idle"
                );
                let busy_ws_id = busy_tab.read(cx).workspace_session_id.clone().unwrap();
                cx.global_mut::<AppState>()
                    .workspace_sessions
                    .remove(&busy_ws_id);
                busy_id
            })
            .unwrap();
        let _ = busy_tab_id;
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        // Mark pinned tab as Working -> verify sidebar-tab-pinned-activity-dot renders
        window
            .update(&mut vcx, |win, _, cx| {
                let pt = win
                    .tabs
                    .iter()
                    .find(|t| t.read(cx).workspace_session_id.as_deref() == Some(&pinned_ws_id))
                    .expect("pinned tab live")
                    .clone();
                pt.update(cx, |t, _| t.activity = AgentActivity::Working);
                cx.notify();
            })
            .unwrap();
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        assert!(
            vcx.debug_bounds("sidebar-tab-pinned-activity-dot")
                .is_some(),
            "sidebar-tab-pinned-activity-dot must render when a pinned tab is Working"
        );

        window
            .read_with(&vcx, |win, cx| {
                let ids: Vec<u64> = win.tabs.iter().map(|t| t.read(cx).id).collect();
                assert!(!ids.contains(&pure_shell_id), "pure stale shell must close");
                assert!(
                    !ids.contains(&stale_agent_tab_id),
                    "stale unpinned agent tab must archive"
                );
                assert!(ids.contains(&fresh_tab_id), "fresh tab must remain open");
                assert!(
                    win.tabs
                        .iter()
                        .any(|t| t.read(cx).workspace_session_id.as_deref()
                            == Some(&pinned_ws_id)),
                    "stale pinned tab must stay live"
                );
                let store = &cx.global::<AppState>().workspace_sessions;
                assert_eq!(
                    store.sessions.len(),
                    3,
                    "pure shell must NOT pollute workspace_sessions (only stale agent, pinned, fresh)"
                );
                assert!(store.get(&stale_agent_ws_id).is_some());
            })
            .unwrap();

        // Open History tab -> stale agent record is visible; click Pin to promote to Pinned
        let history_tab_bounds = vcx
            .debug_bounds("sidebar-tab-history")
            .expect("sidebar-tab-history bounds");
        vcx.simulate_click(history_tab_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        assert!(
            vcx.debug_bounds(leak(format!("sidebar-saved-{stale_agent_ws_id}")))
                .is_some(),
            "stale agent must appear in History tab"
        );

        let pin_bounds = vcx
            .debug_bounds(leak(format!("sidebar-saved-pin-{stale_agent_ws_id}")))
            .expect("history pin button bounds");
        vcx.simulate_click(pin_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        vcx.read(|cx| {
            assert!(
                cx.global::<AppState>()
                    .workspace_sessions
                    .get(&stale_agent_ws_id)
                    .expect("promoted record kept")
                    .pinned,
                "pinning a History record must promote it to Pinned"
            );
        });

        // Insert another stale history record and an unpinned dormant Open (<24h) record,
        // then click Clear History -> only non-pinned History records are removed.
        let extra_id = "ws-extra-stale-history".to_string();
        let dormant_open_id = "ws-dormant-open-fresh".to_string();
        vcx.update(|_, cx| {
            let store = &mut cx.global_mut::<AppState>().workspace_sessions;
            store.upsert(WorkspaceSessionRecord {
                id: extra_id.clone(),
                context_id: ctx_id.clone(),
                context_path: ctx_path.clone(),
                cwd: ctx_path.clone(),
                title: "Old History Item".to_string(),
                custom_title: Some("Old History Item".to_string()),
                color: None,
                pinned: false,
                subtopic: None,
                agent_profile: Some(AgentProfile::Claude),
                agent_session_id: Some("sess-old-2".to_string()),
                created_at_ms: stale_ts,
                last_active_at_ms: stale_ts,
            });
            store.upsert(WorkspaceSessionRecord {
                id: dormant_open_id.clone(),
                context_id: ctx_id.clone(),
                context_path: ctx_path.clone(),
                cwd: ctx_path.clone(),
                title: "Recent Dormant Open".to_string(),
                custom_title: Some("Recent Dormant Open".to_string()),
                color: None,
                pinned: false,
                subtopic: None,
                agent_profile: Some(AgentProfile::Claude),
                agent_session_id: Some("sess-dormant-open".to_string()),
                created_at_ms: now.saturating_sub(60_000),
                last_active_at_ms: now.saturating_sub(60_000),
            });
            crate::app_state::notify_all_windows_workspace_sessions(cx);
        });
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        let clear_bounds = vcx
            .debug_bounds("sidebar-clear-history")
            .expect("sidebar-clear-history bounds");
        vcx.simulate_click(clear_bounds.center(), gpui::Modifiers::none());
        vcx.run_until_parked();

        vcx.read(|cx| {
            let store = &cx.global::<AppState>().workspace_sessions;
            assert!(
                store.get(&extra_id).is_none(),
                "Clear History must remove non-pinned History record"
            );
            assert!(
                store.get(&dormant_open_id).is_some(),
                "Clear History must preserve unpinned dormant Open (<24h) record"
            );
            assert!(
                store.get(&fresh_ws_id).is_some(),
                "Clear History must preserve unpinned live record"
            );
            assert!(
                store.get(&stale_agent_ws_id).is_some(),
                "Clear History must preserve pinned record"
            );
            assert!(
                store.get(&pinned_ws_id).is_some(),
                "Clear History must preserve live pinned record"
            );
        });

        let _ = fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    async fn add_root_via_enter_does_not_crash_and_persists_normalized_path(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = temp_e2e_dir("add-root-enter");
        let projects = dir.join("Projects");
        let hub = projects.join("Backend-Hub");
        fs::create_dir_all(&hub).unwrap();
        let expected_canonical = fs::canonicalize(&projects).unwrap();

        cx.update(|cx| {
            let mut state = AppState::new();
            state.settings.shell = "/bin/sh".to_string();
            state.ai_context_config.roots.clear();
            state.ai_context_config.sidebar_open = true;
            state.custom_tabs.entries.clear();
            cx.set_global(state);
            register_keybindings(cx);
        });

        let window = cx.add_window(|window, cx| {
            let mut win = TermWindow::new(1, window, cx);
            win.open_initial_tab(
                None,
                Some(dir.to_string_lossy().into_owned()),
                None,
                window,
                cx,
            );
            win
        });

        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();

        // Focus `new_root_input`, submit path with trailing `/` via Enter, and verify no double-lease panic.
        window
            .update(&mut vcx, |win, window, cx| {
                win.ai_panel.roots_popover_open = true;
                let fh = win.ai_panel.new_root_input.read(cx).focus_handle.clone();
                fh.focus(window, cx);
                cx.notify();
            })
            .unwrap();
        vcx.run_until_parked();

        let with_trailing = format!("{}/", projects.display());
        vcx.simulate_input(&with_trailing);
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        vcx.run_until_parked();

        vcx.read(|cx| {
            let roots = &cx.global::<AppState>().ai_context_config.roots;
            assert_eq!(roots.len(), 1);
            assert_eq!(
                roots[0].path,
                expected_canonical.to_string_lossy().as_ref(),
                "submitted root path must be canonicalized without trailing slash"
            );
            assert!(roots[0].enabled);
            assert!(roots[0].hub_mode);
        });

        window
            .read_with(&vcx, |win, cx| {
                assert_eq!(win.ai_panel.new_root_input.read(cx).text, "");
                assert!(
                    win.ai_panel
                        .catalog
                        .contexts
                        .iter()
                        .any(|c| c.name == "Backend-Hub"),
                    "catalog must rescan and discover hubs under the newly added root"
                );
            })
            .unwrap();

        let _ = fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    async fn context_group_header_renders_and_collapse_hides_members(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = temp_e2e_dir("context-group");
        let folder = dir.join("Notes");
        fs::create_dir_all(&folder).unwrap();

        cx.update(|cx| {
            let mut state = AppState::new();
            state.settings.shell = "/bin/sh".to_string();
            state.ai_context_config.roots.clear();
            state.ai_context_config.context_groups.clear();
            state.ai_context_config.context_group_of.clear();
            state.ai_context_config.sidebar_open = true;
            state.custom_tabs.entries.clear();
            cx.set_global(state);
            register_keybindings(cx);
        });

        let window = cx.add_window(|window, cx| {
            let mut win = TermWindow::new(1, window, cx);
            win.open_initial_tab(
                None,
                Some(dir.to_string_lossy().into_owned()),
                None,
                window,
                cx,
            );
            win
        });

        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();
        window
            .update(&mut vcx, |win, _, cx| {
                win.add_ai_root_path(folder.clone(), RootKind::Folder, cx);
            })
            .unwrap();
        vcx.run_until_parked();

        let context_id = window
            .update(&mut vcx, |win, _, cx| {
                let id = win.ai_panel.catalog.contexts[0].id.clone();
                win.update_context_config(cx, |cfg| {
                    let gid = cfg.create_group("Work");
                    cfg.assign_context_group(&id, Some(&gid));
                });
                id
            })
            .unwrap();
        vcx.run_until_parked();

        let row: &'static str = Box::leak(format!("ctx-row-{context_id}").into_boxed_str());
        assert!(vcx.debug_bounds(row).is_some());
        let header = vcx.debug_bounds("ctx-group-g-work").expect("group header");
        vcx.simulate_click(header.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("ctx-group-g-work").is_some());
        assert!(vcx.debug_bounds(row).is_none());
    }

    #[gpui::test]
    async fn contexts_can_be_dragged_hidden_and_shown_again(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = temp_e2e_dir("drag-hide");
        let folders = [dir.join("Alpha"), dir.join("Beta")];
        for folder in &folders {
            fs::create_dir_all(folder).unwrap();
        }

        cx.update(|cx| {
            let mut state = AppState::new();
            state.settings.shell = "/bin/sh".to_string();
            state.ai_context_config = ContextConfig {
                roots: Vec::new(),
                sidebar_open: true,
                ..ContextConfig::default()
            };
            state.custom_tabs.entries.clear();
            cx.set_global(state);
            register_keybindings(cx);
        });

        let window = cx.add_window(|window, cx| {
            let mut win = TermWindow::new(1, window, cx);
            win.open_initial_tab(
                None,
                Some(dir.to_string_lossy().into_owned()),
                None,
                window,
                cx,
            );
            win
        });

        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();
        window
            .update(&mut vcx, |win, _, cx| {
                for folder in &folders {
                    win.add_ai_root_path(folder.clone(), RootKind::Folder, cx);
                }
            })
            .unwrap();
        vcx.run_until_parked();

        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let [alpha, beta] = folders.map(|f| crate::ai_contexts::folder_context_id(&f));
        let alpha_row = leak(format!("ctx-row-{alpha}"));
        let beta_row = leak(format!("ctx-row-{beta}"));

        let from = vcx.debug_bounds(beta_row).expect("beta row").center();
        let to = vcx.debug_bounds(alpha_row).expect("alpha row").center();
        let none = gpui::Modifiers::none();
        vcx.simulate_mouse_down(from, gpui::MouseButton::Left, none);
        vcx.simulate_mouse_move(to, gpui::MouseButton::Left, none);
        vcx.simulate_mouse_up(to, gpui::MouseButton::Left, none);
        vcx.run_until_parked();
        assert!(
            vcx.debug_bounds(beta_row).unwrap().origin.y
                < vcx.debug_bounds(alpha_row).unwrap().origin.y
        );

        window
            .update(&mut vcx, |win, _, cx| win.hide_context(&alpha, cx))
            .unwrap();
        vcx.run_until_parked();
        assert!(vcx.debug_bounds(alpha_row).is_none());

        window
            .update(&mut vcx, |win, _, cx| {
                win.ai_panel.roots_popover_open = true;
                cx.notify();
            })
            .unwrap();
        vcx.run_until_parked();
        let show = vcx
            .debug_bounds(leak(format!("hidden-show-{alpha}")))
            .expect("show action");
        vcx.simulate_click(show.center(), none);
        vcx.run_until_parked();
        assert!(vcx.debug_bounds(alpha_row).is_some());
    }

    #[gpui::test]
    async fn add_folder_root_appears_as_single_context(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = temp_e2e_dir("add-folder-root");
        let folder = dir.join("Notes");
        fs::create_dir_all(folder.join("sub-a")).unwrap();
        fs::create_dir_all(folder.join("sub-b")).unwrap();
        fs::write(folder.join("sub-a").join("CLAUDE.md"), "a").unwrap();
        let canonical = fs::canonicalize(&folder).unwrap();

        cx.update(|cx| {
            let mut state = AppState::new();
            state.settings.shell = "/bin/sh".to_string();
            state.ai_context_config.roots.clear();
            state.ai_context_config.sidebar_open = true;
            state.custom_tabs.entries.clear();
            cx.set_global(state);
            register_keybindings(cx);
        });

        let window = cx.add_window(|window, cx| {
            let mut win = TermWindow::new(1, window, cx);
            win.open_initial_tab(
                None,
                Some(dir.to_string_lossy().into_owned()),
                None,
                window,
                cx,
            );
            win
        });

        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();

        let add = vcx.debug_bounds("sidebar-add-btn").expect("add button");
        vcx.simulate_click(add.center(), gpui::Modifiers::none());
        vcx.run_until_parked();
        assert!(vcx.debug_bounds("add-menu-root").is_some());
        assert!(vcx.debug_bounds("add-menu-folder").is_some());
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();

        window
            .update(&mut vcx, |win, _, cx| {
                assert!(win.ai_panel.add_menu.is_none());
                win.add_ai_root_path(folder.clone(), RootKind::Folder, cx);
            })
            .unwrap();
        vcx.run_until_parked();

        window
            .read_with(&vcx, |win, _| {
                let contexts = &win.ai_panel.catalog.contexts;
                assert_eq!(contexts.len(), 1);
                assert_eq!(contexts[0].name, "Notes");
                assert_eq!(contexts[0].path, canonical);
            })
            .unwrap();

        let _ = fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    async fn double_click_agent_sets_default_and_shows_default_icon(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = temp_e2e_dir("double-click-default-agent");

        cx.update(|cx| {
            let mut state = AppState::new();
            state.settings.shell = "/bin/sh".to_string();
            state.ai_context_config.roots.clear();
            state.ai_context_config.selected_agent_profile = AgentProfile::Agy;
            state.ai_context_config.sidebar_open = true;
            state.custom_tabs.entries.clear();
            cx.set_global(state);
            register_keybindings(cx);
        });

        let window = cx.add_window(|window, cx| {
            let mut win = TermWindow::new(1, window, cx);
            win.open_initial_tab(
                None,
                Some(dir.to_string_lossy().into_owned()),
                None,
                window,
                cx,
            );
            win
        });

        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();

        assert!(vcx.debug_bounds("sidebar-agent-default-agy").is_some());
        assert!(vcx.debug_bounds("sidebar-agent-default-claude").is_none());

        // Single-click Claude selects it locally without changing persisted default.
        let claude_center = vcx
            .debug_bounds("sidebar-agent-claude")
            .expect("claude pill")
            .center();
        vcx.simulate_click(claude_center, gpui::Modifiers::none());
        vcx.run_until_parked();

        window
            .read_with(&vcx, |win, _| {
                assert_eq!(win.ai_panel.selected_agent, AgentProfile::Claude);
            })
            .unwrap();
        vcx.read(|cx| {
            assert_eq!(
                cx.global::<AppState>()
                    .ai_context_config
                    .selected_agent_profile,
                AgentProfile::Agy
            );
        });
        assert!(vcx.debug_bounds("sidebar-agent-default-agy").is_some());

        // Double-click Claude promotes it to persisted default agent and moves the star icon.
        vcx.simulate_event(gpui::MouseDownEvent {
            position: claude_center,
            modifiers: gpui::Modifiers::none(),
            button: MouseButton::Left,
            click_count: 2,
            first_mouse: false,
        });
        vcx.simulate_mouse_up(claude_center, MouseButton::Left, gpui::Modifiers::none());
        vcx.run_until_parked();

        vcx.read(|cx| {
            assert_eq!(
                cx.global::<AppState>()
                    .ai_context_config
                    .selected_agent_profile,
                AgentProfile::Claude
            );
        });
        assert!(vcx.debug_bounds("sidebar-agent-default-claude").is_some());
        assert!(vcx.debug_bounds("sidebar-agent-default-agy").is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
