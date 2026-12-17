use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

use gpui::{
    AnyElement, Context, CursorStyle, Decorations, Entity, FocusHandle, Focusable, KeyDownEvent,
    MouseButton, ResizeEdge, SharedString, Subscription, Tiling, Window, WindowButton, anchored,
    div, prelude::*, px, svg,
};

use crate::ai_contexts::{
    ContextOrderOp, DiscoveredContext, DiscoveredSkill, TriggerMode, build_agent_bare_command,
    discover_catalog, resolve_cli_context,
};
use crate::ai_contexts_view::AiContextsPanelState;
use crate::app_state::{
    AppState, CloseTab, CopyAction, CustomizeTab, DetachTabToWindow, FindAction,
    FocusContextSearch, FocusNextPane, FocusPaneDown, FocusPaneLeft, FocusPaneRight, FocusPaneUp,
    FocusPrevPane, LastActiveTab, MoveTabLeft, MoveTabRight, NewTab, NewWindow, NextTab, OpenAbout,
    OpenPreferences, OpenShortcuts, OpenSkillLauncher, PasteAction, PrevTab,
    ReattachTabToMainWindow, SelectAllAction, SplitHorizontal, SplitVertical, SwitchTab1,
    SwitchTab2, SwitchTab3, SwitchTab4, SwitchTab5, SwitchTab6, SwitchTab7, SwitchTab8, SwitchTab9,
    SwitchTab10, ToggleContextSidebar, ToggleCustomTabs, ToggleFullscreen, ToggleMainMenu,
    ToggleOverview, ZoomIn, ZoomOut, ZoomReset, notify_all_windows_custom_tabs,
    notify_all_windows_settings, notify_all_windows_workspace_sessions, open_about_window,
    open_preferences_window, open_shortcuts_window, reattach_tab_to_main_window,
    spawn_detached_tty_window, spawn_new_window,
};
use crate::config::{ColorScheme, home_dir};
use crate::custom_tabs::CustomTabEntry;
use crate::i18n::tr;
use crate::palette::{CustomColor, PaletteScheme};
use crate::shell::{SessionKind, existing_directory, format_with_tilde};
use crate::split_pane::{PaneDirection, SplitAxis, SplitNode, TabSplitState};
use crate::terminal_view::{AgentActivity, AiContextTabInit, TermTab, TermTabEvent};
use crate::text_input::TextInput;
use crate::workspace_sessions::{
    WorkspaceSessionRecord, WorkspaceSessionsStore, build_resume_command, normalize_subtopic,
    now_ms,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Terminal,
    Overview,
    CustomTabs,
}

#[derive(Clone, Debug)]
pub enum ContextMenuTarget {
    Hub { context_id: String },
    Session { tab_id: u64 },
    SavedSession { session_id: String },
    Skill { skill: DiscoveredSkill },
}

#[derive(Clone, Debug)]
pub struct WindowContextMenu {
    pub position: gpui::Point<gpui::Pixels>,
    pub target: ContextMenuTarget,
}

#[derive(Clone, Debug)]
pub enum ResizeDrag {
    SidebarWidth {
        start_x: f32,
        start_width: f32,
    },
    SkillsHeight {
        start_y: f32,
        start_height: f32,
    },
    SplitRatio {
        tab_id: u64,
        path: Vec<bool>,
        axis: SplitAxis,
        start_pos: f32,
        start_ratio: f32,
        container_extent: f32,
    },
}

#[derive(Clone)]
struct DraggedTab {
    index: usize,
}

#[derive(Clone)]
struct DraggedCustomEntry {
    id: u64,
}

pub struct CustomizeState {
    tab_id: Option<u64>,
    workspace_session_id: Option<String>,
    name_input: Entity<TextInput>,
    subtopic_input: Entity<TextInput>,
    command_input: Entity<TextInput>,
}

enum CloseConfirm {
    Tab(usize),
    Window,
}

pub struct TermWindow {
    pub id: u64,
    focus_handle: FocusHandle,
    pub tabs: Vec<Entity<TermTab>>,
    pub tab_splits: HashMap<u64, TabSplitState<Entity<TermTab>>>,
    pub active_index: usize,
    previous_tab_id: Option<u64>,
    tab_subscriptions: Vec<(u64, Subscription)>,
    pub view_mode: ViewMode,
    pub tty_only: bool,
    pub menu_open: bool,
    pub customize: Option<CustomizeState>,
    pub context_menu: Option<WindowContextMenu>,
    pub resize_drag: Option<ResizeDrag>,
    pub canvas_drop_zone: Option<PaneDirection>,
    selected_custom_ids: HashSet<u64>,
    deleting_tab_ids: HashSet<u64>,
    close_confirm: Option<CloseConfirm>,
    force_close: bool,
    bell_flash: bool,
    bell_generation: u64,
    pub scheme: PaletteScheme,
    pub ai_panel: AiContextsPanelState,
}

impl TermWindow {
    pub fn new(id: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_mode(id, false, window, cx)
    }

    pub fn new_tty_only(id: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_with_mode(id, true, window, cx)
    }

    fn new_with_mode(id: u64, tty_only: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scheme = cx.global::<AppState>().scheme_for(window.appearance());
        let focus_handle = cx.focus_handle();
        let mut ai_panel = AiContextsPanelState::new(&scheme, cx);
        if tty_only {
            ai_panel.sidebar_open = false;
        }

        cx.observe_window_appearance(window, |this, window, cx| {
            this.apply_appearance(window.appearance(), cx);
        })
        .detach();

        cx.observe_button_layout_changed(window, |_, _, cx| cx.notify())
            .detach();

        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let mut allow = true;
            let _ = weak.update(cx, |this, cx| {
                allow = this.handle_window_close_request(window, cx);
            });
            allow
        });

        let mut win = Self {
            id,
            focus_handle,
            tabs: Vec::new(),
            tab_splits: HashMap::new(),
            active_index: 0,
            previous_tab_id: None,
            tab_subscriptions: Vec::new(),
            view_mode: ViewMode::Terminal,
            tty_only,
            menu_open: false,
            customize: None,
            context_menu: None,
            resize_drag: None,
            canvas_drop_zone: None,
            selected_custom_ids: HashSet::new(),
            deleting_tab_ids: HashSet::new(),
            close_confirm: None,
            force_close: false,
            bell_flash: false,
            bell_generation: 0,
            scheme,
            ai_panel,
        };
        if !tty_only {
            win.start_ai_catalog_scan(cx);
        }
        win
    }

    pub fn open_initial_tab(
        &mut self,
        command: Option<Vec<String>>,
        cwd: Option<String>,
        title: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (cli_ctx_query, cli_agent, roots, show_non_hub) = {
            let state = cx.global::<AppState>();
            let (roots, _) = state.effective_ai_roots();
            (
                state.cli_context_query.clone(),
                state.cli_agent_override,
                roots,
                state.ai_context_config.show_non_hub_folders,
            )
        };

        if let Some(query) = cli_ctx_query
            && command.is_none()
            && cwd.is_none()
        {
            let catalog = discover_catalog(&roots, show_non_hub);
            if let Some(found) = resolve_cli_context(&catalog, &query).cloned() {
                self.ai_panel.catalog = catalog;
                self.ai_panel.selected_context_id = Some(found.id.clone());
                self.ai_panel.pending_cli_context = None;
                self.ai_panel.cli_launch_applied = true;
                let effective_cwd = found.path.to_string_lossy().into_owned();
                let effective_title = title.clone().unwrap_or_else(|| found.name.clone());
                let agent_cmd = cli_agent.map(build_agent_bare_command);
                self.open_ai_context_tab_with_init(
                    AiContextTabInit {
                        context_id: found.id,
                        title: Some(effective_title),
                        color: Some(found.color),
                        command: agent_cmd,
                        submit: true,
                        draft: None,
                        workspace_session_id: None,
                        agent_profile: cli_agent,
                        agent_session_id: None,
                        subtopic: None,
                        pinned: false,
                        custom_title: None,
                    },
                    &effective_cwd,
                    window,
                    cx,
                );
                self.start_ai_skills_scan(cx);
                return;
            } else {
                let msg = format!("Context '{query}' not found; showing All Sessions.");
                eprintln!("velocitty: {msg}");
                self.ai_panel.notice = Some(msg);
                self.ai_panel.pending_cli_context = None;
            }
        }

        self.new_tab(command.as_deref(), cwd.as_deref(), None, true, window, cx);
        if let Some(title) = title
            && let Some(tab) = self.current_tab().cloned()
        {
            tab.update(cx, |t, cx| {
                t.custom_title = Some(title);
                t.recompute_titles(cx);
            });
        }
    }

    pub fn open_startup_entries(
        &mut self,
        entries: &[CustomTabEntry],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for entry in entries {
            self.new_tab(None, Some(&entry.cwd), Some(entry), true, window, cx);
        }
        if !self.tabs.is_empty() {
            self.select_tab(0, window, cx);
        }
    }

    pub fn has_custom_entry(&self, entry_id: u64, cx: &gpui::App) -> bool {
        self.tabs
            .iter()
            .any(|t| t.read(cx).custom_entry_id == Some(entry_id))
    }

    pub fn current_tab(&self) -> Option<&Entity<TermTab>> {
        self.tabs.get(self.active_index)
    }

    pub fn visible_tab_indices(&self, cx: &gpui::App) -> Vec<usize> {
        let Some(selected) = self.ai_panel.selected_context_id.as_deref() else {
            return (0..self.tabs.len()).collect();
        };
        self.tabs
            .iter()
            .enumerate()
            .filter_map(|(idx, tab)| {
                if tab.read(cx).ai_context_id.as_deref() == Some(selected) {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn visible_current_tab(&self, cx: &gpui::App) -> Option<&Entity<TermTab>> {
        let tab = self.tabs.get(self.active_index)?;
        let Some(selected) = self.ai_panel.selected_context_id.as_deref() else {
            return Some(tab);
        };
        if tab.read(cx).ai_context_id.as_deref() == Some(selected) {
            Some(tab)
        } else {
            None
        }
    }

    pub fn launch_ai_context_by_path(
        &mut self,
        path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Context")
            .to_string();
        let root_name = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("root");
        let id = crate::ai_contexts::context_id_for(root_name, &name);
        let cwd = path.to_string_lossy().into_owned();
        self.open_ai_context_tab_in_window(
            id,
            name,
            Some(CustomColor::Teal),
            &cwd,
            None,
            true,
            None,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_ai_context_tab_in_window(
        &mut self,
        context_id: String,
        title: String,
        color: Option<CustomColor>,
        cwd: &str,
        command: Option<String>,
        submit: bool,
        draft: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_ai_context_tab_with_init(
            AiContextTabInit {
                context_id,
                title: Some(title),
                color,
                command,
                submit,
                draft,
                workspace_session_id: None,
                agent_profile: None,
                agent_session_id: None,
                subtopic: None,
                pinned: false,
                custom_title: None,
            },
            cwd,
            window,
            cx,
        );
    }

    pub fn open_ai_context_tab_with_init(
        &mut self,
        ai_init: AiContextTabInit,
        cwd: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.spawn_tab_internal(None, Some(cwd), None, Some(ai_init), true, window, cx);
    }

    pub fn new_tab(
        &mut self,
        command: Option<&[String]>,
        cwd: Option<&str>,
        restore: Option<&CustomTabEntry>,
        at_end: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ai_init = if restore.is_none()
            && command.is_none()
            && let Some(ctx) = self.ai_panel.active_context().cloned()
        {
            Some(AiContextTabInit {
                context_id: ctx.id,
                title: Some(ctx.name),
                color: Some(ctx.color),
                command: None,
                submit: true,
                draft: None,
                workspace_session_id: None,
                agent_profile: None,
                agent_session_id: None,
                subtopic: None,
                pinned: false,
                custom_title: None,
            })
        } else {
            None
        };
        let active_ctx_cwd = if cwd.is_none() && restore.is_none() {
            self.visible_current_tab(cx)
                .map(|t| {
                    t.read(cx)
                        .current_directory()
                        .to_string_lossy()
                        .into_owned()
                })
                .or_else(|| {
                    self.ai_panel
                        .active_context()
                        .map(|c| c.path.to_string_lossy().into_owned())
                })
        } else {
            None
        };
        self.spawn_tab_internal(
            command,
            cwd.or(active_ctx_cwd.as_deref()),
            restore,
            ai_init,
            at_end,
            window,
            cx,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_tab_internal(
        &mut self,
        command: Option<&[String]>,
        cwd: Option<&str>,
        restore: Option<&CustomTabEntry>,
        ai_init: Option<AiContextTabInit>,
        at_end: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inherited_cwd = cwd.map(str::to_string).or_else(|| {
            self.visible_current_tab(cx).map(|t| {
                t.read(cx)
                    .current_directory()
                    .to_string_lossy()
                    .into_owned()
            })
        });
        let (tab_id, settings) = {
            let state = cx.global_mut::<AppState>();
            (state.alloc_tab_id(), state.settings.clone())
        };
        let scheme = self.scheme.clone();
        let mut ai_init = ai_init;
        if let Some(init) = ai_init.as_mut()
            && init.workspace_session_id.is_none()
        {
            init.workspace_session_id = Some(WorkspaceSessionsStore::generate_id());
        }
        let is_context_tab = ai_init.is_some();
        let tab = cx.new(|cx| {
            TermTab::new(
                tab_id,
                settings,
                scheme,
                command,
                inherited_cwd.as_deref(),
                restore,
                ai_init,
                cx,
            )
            .expect("failed to create terminal tab")
        });

        let sub = cx.subscribe_in(&tab, window, move |this, entity, event, window, cx| {
            this.on_tab_event(entity, event, window, cx);
        });
        self.tab_subscriptions.push((tab_id, sub));

        let insert_idx = if at_end || self.tabs.is_empty() {
            self.tabs.len()
        } else {
            (self.active_index + 1).min(self.tabs.len())
        };
        self.tabs.insert(insert_idx, tab);
        if is_context_tab {
            self.sync_tab_to_workspace_history(tab_id, cx);
        }
        if self.view_mode != ViewMode::Overview {
            self.select_tab(insert_idx, window, cx);
        } else {
            self.update_window_title(window, cx);
        }
        cx.notify();
    }

    pub fn attach_detached_tab(
        &mut self,
        primary: Entity<TermTab>,
        split_state: Option<TabSplitState<Entity<TermTab>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let primary_id = primary.read(cx).id;
        let ctx_id = primary.read(cx).ai_context_id.clone();
        let panes = if let Some(split) = split_state {
            let mut list = Vec::new();
            split.root.collect_leaves(&mut list);
            self.tab_splits.insert(primary_id, split);
            list
        } else {
            vec![primary.clone()]
        };
        for pane in panes {
            let pane_id = pane.read(cx).id;
            let sub = cx.subscribe_in(&pane, window, move |this, entity, event, window, cx| {
                this.on_tab_event(entity, event, window, cx);
            });
            self.tab_subscriptions.push((pane_id, sub));
        }
        self.tabs.push(primary);
        if !self.tty_only
            && let Some(cid) = ctx_id
            && self.ai_panel.catalog.contexts.iter().any(|c| c.id == cid)
        {
            self.ai_panel.selected_context_id = Some(cid);
        }
        self.view_mode = ViewMode::Terminal;
        self.select_tab(self.tabs.len() - 1, window, cx);
    }

    pub fn pane_count_for_tab(&self, tab_id: u64) -> usize {
        self.tab_splits
            .get(&tab_id)
            .map_or(1, |s| s.root.pane_count())
    }

    pub fn all_panes_for_tab(&self, tab: &Entity<TermTab>, cx: &gpui::App) -> Vec<Entity<TermTab>> {
        let tab_id = tab.read(cx).id;
        if let Some(split) = self.tab_splits.get(&tab_id) {
            let mut out = Vec::new();
            split.root.collect_leaves(&mut out);
            out
        } else {
            vec![tab.clone()]
        }
    }

    pub fn tab_aggregated_activity(&self, tab: &Entity<TermTab>, cx: &gpui::App) -> AgentActivity {
        let panes = self.all_panes_for_tab(tab, cx);
        if panes
            .iter()
            .any(|p| p.read(cx).activity == AgentActivity::Error)
        {
            AgentActivity::Error
        } else if panes
            .iter()
            .any(|p| p.read(cx).activity == AgentActivity::Waiting)
        {
            AgentActivity::Waiting
        } else if panes
            .iter()
            .any(|p| p.read(cx).activity == AgentActivity::Working)
        {
            AgentActivity::Working
        } else if panes
            .iter()
            .any(|p| p.read(cx).activity == AgentActivity::Done)
        {
            AgentActivity::Done
        } else {
            AgentActivity::Idle
        }
    }

    pub fn active_focused_pane(&self, cx: &gpui::App) -> Option<Entity<TermTab>> {
        let primary = self.visible_current_tab(cx)?;
        let primary_id = primary.read(cx).id;
        if let Some(split) = self.tab_splits.get(&primary_id) {
            let target = split.focused_pane_id;
            Some(
                split
                    .root
                    .find_by(&|p| p.read(cx).id == target)
                    .unwrap_or_else(|| split.root.first_leaf())
                    .clone(),
            )
        } else {
            Some(primary.clone())
        }
    }

    fn tab_index_for_pane(&self, pane_id: u64, cx: &gpui::App) -> Option<usize> {
        self.tabs.iter().position(|tab| {
            let primary_id = tab.read(cx).id;
            primary_id == pane_id
                || self
                    .tab_splits
                    .get(&primary_id)
                    .is_some_and(|s| s.root.find_by(&|p| p.read(cx).id == pane_id).is_some())
        })
    }

    pub fn new_clean_tab_in_context(
        &mut self,
        ctx: Option<&DiscoveredContext>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(ctx) = ctx {
            self.ai_panel.selected_context_id = Some(ctx.id.clone());
            self.ai_panel.collapsed_contexts.remove(&ctx.id);
            let cwd = ctx.path.to_string_lossy().into_owned();
            self.open_ai_context_tab_in_window(
                ctx.id.clone(),
                ctx.name.clone(),
                Some(ctx.color),
                &cwd,
                None,
                true,
                None,
                window,
                cx,
            );
            self.start_ai_skills_scan(cx);
            return;
        }
        let cwd = self.active_focused_pane(cx).map(|p| {
            p.read(cx)
                .current_directory()
                .to_string_lossy()
                .into_owned()
        });
        self.new_tab(None, cwd.as_deref(), None, false, window, cx);
    }

    pub fn split_active_pane(
        &mut self,
        axis: SplitAxis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(primary) = self.visible_current_tab(cx).cloned() else {
            self.new_clean_tab_in_context(None, window, cx);
            return;
        };
        let Some(focused) = self.active_focused_pane(cx) else {
            return;
        };
        let (primary_id, ai_init) = {
            let t = primary.read(cx);
            let init = t.ai_context_id.as_ref().map(|cid| AiContextTabInit {
                context_id: cid.clone(),
                title: Some(t.title.clone()),
                color: t.custom_color,
                command: None,
                submit: true,
                draft: None,
                workspace_session_id: None,
                agent_profile: None,
                agent_session_id: None,
                subtopic: None,
                pinned: false,
                custom_title: None,
            });
            (t.id, init)
        };
        let (focused_id, cwd) = {
            let f = focused.read(cx);
            (f.id, f.current_directory().to_string_lossy().into_owned())
        };
        let (pane_id, settings) = {
            let state = cx.global_mut::<AppState>();
            (state.alloc_tab_id(), state.settings.clone())
        };
        let scheme = self.scheme.clone();
        let new_pane = cx.new(|cx| {
            TermTab::new(
                pane_id,
                settings,
                scheme,
                None,
                Some(&cwd),
                None,
                ai_init,
                cx,
            )
            .expect("failed to create split pane")
        });
        let sub = cx.subscribe_in(&new_pane, window, move |this, entity, event, window, cx| {
            this.on_tab_event(entity, event, window, cx);
        });
        self.tab_subscriptions.push((pane_id, sub));

        if let Some(split) = self.tab_splits.get_mut(&primary_id) {
            if !split
                .root
                .split_leaf(&|p| p.read(cx).id == focused_id, axis, new_pane.clone())
            {
                let first_id = split.root.first_leaf().read(cx).id;
                split
                    .root
                    .split_leaf(&|p| p.read(cx).id == first_id, axis, new_pane.clone());
            }
            split.focused_pane_id = pane_id;
        } else {
            let mut root = SplitNode::Leaf(primary);
            root.split_leaf(&|p| p.read(cx).id == focused_id, axis, new_pane.clone());
            self.tab_splits.insert(
                primary_id,
                TabSplitState {
                    root,
                    focused_pane_id: pane_id,
                },
            );
        }

        self.view_mode = ViewMode::Terminal;
        let focus = new_pane.read(cx).focus_handle.clone();
        focus.focus(window, cx);
        cx.notify();
    }

    pub fn close_pane_by_id(
        &mut self,
        pane_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(idx) = self.tabs.iter().position(|tab| {
            let primary_id = tab.read(cx).id;
            self.tab_splits
                .get(&primary_id)
                .is_some_and(|s| s.root.find_by(&|p| p.read(cx).id == pane_id).is_some())
        }) else {
            return false;
        };

        let old_primary_id = self.tabs[idx].read(cx).id;
        let Some(split) = self.tab_splits.remove(&old_primary_id) else {
            return false;
        };
        let focused_id = split.focused_pane_id;
        let old_panes = {
            let mut v = Vec::new();
            split.root.collect_leaves(&mut v);
            v
        };
        let (maybe_root, removed) = split.root.remove_leaf(&|p| p.read(cx).id == pane_id);
        if !removed {
            if let Some(root) = maybe_root {
                self.tab_splits.insert(
                    old_primary_id,
                    TabSplitState {
                        root,
                        focused_pane_id: focused_id,
                    },
                );
            }
            return false;
        }

        self.tab_subscriptions.retain(|(id, _)| *id != pane_id);
        if let Some(dead_pane) = old_panes.into_iter().find(|p| p.read(cx).id == pane_id) {
            dead_pane.update(cx, |t, _| {
                t.closing = true;
                t.backend.hangup();
            });
        }

        if let Some(root) = maybe_root {
            let next_primary = root.first_leaf().clone();
            let next_primary_id = next_primary.read(cx).id;
            self.tabs[idx] = next_primary;
            if root.pane_count() > 1 {
                let next_focus = if focused_id == pane_id
                    || root.find_by(&|p| p.read(cx).id == focused_id).is_none()
                {
                    next_primary_id
                } else {
                    focused_id
                };
                self.tab_splits.insert(
                    next_primary_id,
                    TabSplitState {
                        root,
                        focused_pane_id: next_focus,
                    },
                );
            }
        }
        self.focus_active_terminal(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
        true
    }

    pub fn focus_pane_in_direction(
        &mut self,
        dir: PaneDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(primary) = self.visible_current_tab(cx).cloned() else {
            return;
        };
        let primary_id = primary.read(cx).id;
        let Some(split) = self.tab_splits.get_mut(&primary_id) else {
            return;
        };
        let focused_id = split.focused_pane_id;
        let Some(target) = split
            .root
            .neighbor_in_direction(&|p| p.read(cx).id == focused_id, dir)
            .cloned()
        else {
            return;
        };
        let target_id = target.read(cx).id;
        split.focused_pane_id = target_id;
        self.view_mode = ViewMode::Terminal;
        target.read(cx).focus_handle.clone().focus(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub fn cycle_split_pane(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(primary) = self.visible_current_tab(cx).cloned() else {
            return;
        };
        let primary_id = primary.read(cx).id;
        let Some(split) = self.tab_splits.get_mut(&primary_id) else {
            return;
        };
        let focused_id = split.focused_pane_id;
        let Some(target) = split
            .root
            .cycle_pane(&|p| p.read(cx).id == focused_id, forward)
            .cloned()
        else {
            return;
        };
        let target_id = target.read(cx).id;
        split.focused_pane_id = target_id;
        self.view_mode = ViewMode::Terminal;
        target.read(cx).focus_handle.clone().focus(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub fn close_active_pane_or_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.visible_current_tab(cx).cloned() else {
            return;
        };
        let tab_id = tab.read(cx).id;
        if self.pane_count_for_tab(tab_id) > 1
            && let Some(focused) = self.active_focused_pane(cx)
        {
            let focused_id = focused.read(cx).id;
            if self.close_pane_by_id(focused_id, window, cx) {
                return;
            }
        }
        if let Some(idx) = self.tabs.iter().position(|t| t.read(cx).id == tab_id) {
            self.request_close_tab(idx, window, cx);
        }
    }

    pub fn detach_tab_to_tty_window(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if idx >= self.tabs.len() {
            return;
        }
        if self.tty_only && self.tabs.len() <= 1 {
            return;
        }
        let primary = self.tabs.remove(idx);
        let primary_id = primary.read(cx).id;
        let split_state = self.tab_splits.remove(&primary_id);
        let mut moved_ids = vec![primary_id];
        if let Some(split) = &split_state {
            let mut leaves = Vec::new();
            split.root.collect_leaves(&mut leaves);
            moved_ids = leaves.into_iter().map(|p| p.read(cx).id).collect();
        }
        self.tab_subscriptions
            .retain(|(id, _)| !moved_ids.contains(id));
        if let Some(cust) = &self.customize
            && cust.tab_id.is_some_and(|tid| moved_ids.contains(&tid))
        {
            self.customize = None;
        }

        spawn_detached_tty_window(primary, split_state, cx);

        if self.tabs.is_empty() && self.tty_only {
            self.force_close = true;
            window.remove_window();
            return;
        }

        let visible = self.visible_tab_indices(cx);
        if visible.is_empty() {
            if !self.tabs.is_empty() && self.active_index >= self.tabs.len() {
                self.active_index = self.tabs.len() - 1;
            }
            self.focus_active_terminal(window, cx);
            self.update_window_title(window, cx);
        } else if let Some(next_visible) = visible
            .iter()
            .copied()
            .find(|&v| v >= idx)
            .or_else(|| visible.last().copied())
        {
            self.select_tab(next_visible, window, cx);
        }
        cx.notify();
    }

    pub fn reattach_tab_to_main(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tty_only || idx >= self.tabs.len() {
            return;
        }
        let primary = self.tabs.remove(idx);
        let primary_id = primary.read(cx).id;
        let split_state = self.tab_splits.remove(&primary_id);
        let mut moved_ids = vec![primary_id];
        if let Some(split) = &split_state {
            let mut leaves = Vec::new();
            split.root.collect_leaves(&mut leaves);
            moved_ids = leaves.into_iter().map(|p| p.read(cx).id).collect();
        }
        self.tab_subscriptions
            .retain(|(id, _)| !moved_ids.contains(id));
        if let Some(cust) = &self.customize
            && cust.tab_id.is_some_and(|tid| moved_ids.contains(&tid))
        {
            self.customize = None;
        }

        reattach_tab_to_main_window(primary, split_state, cx);

        if self.tabs.is_empty() {
            self.force_close = true;
            window.remove_window();
            return;
        }

        let next_idx = idx.min(self.tabs.len() - 1);
        self.select_tab(next_idx, window, cx);
        cx.notify();
    }

    pub fn drop_tab_onto_canvas(
        &mut self,
        dragged_idx: usize,
        zone: PaneDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dragged_idx >= self.tabs.len() {
            return;
        }
        let axis = match zone {
            PaneDirection::Left | PaneDirection::Right => SplitAxis::Vertical,
            PaneDirection::Up | PaneDirection::Down => SplitAxis::Horizontal,
        };
        let dragged_first = matches!(zone, PaneDirection::Left | PaneDirection::Up);
        let visible = self.visible_tab_indices(cx);

        if visible.len() <= 1 {
            let primary = self.tabs[dragged_idx].clone();
            let (primary_id, ai_init, cwd) = {
                let t = primary.read(cx);
                let init = t.ai_context_id.as_ref().map(|cid| AiContextTabInit {
                    context_id: cid.clone(),
                    title: t.context_title.clone().or_else(|| Some(t.title.clone())),
                    color: t.custom_color,
                    command: None,
                    submit: true,
                    draft: None,
                    workspace_session_id: None,
                    agent_profile: None,
                    agent_session_id: None,
                    subtopic: None,
                    pinned: false,
                    custom_title: None,
                });
                (
                    t.id,
                    init,
                    t.current_directory().to_string_lossy().into_owned(),
                )
            };
            let (pane_id, settings) = {
                let state = cx.global_mut::<AppState>();
                (state.alloc_tab_id(), state.settings.clone())
            };
            let scheme = self.scheme.clone();
            let new_pane = cx.new(|cx| {
                TermTab::new(
                    pane_id,
                    settings,
                    scheme,
                    None,
                    Some(&cwd),
                    None,
                    ai_init,
                    cx,
                )
                .expect("failed to create companion split pane")
            });
            let sub = cx.subscribe_in(&new_pane, window, move |this, entity, event, window, cx| {
                this.on_tab_event(entity, event, window, cx);
            });
            self.tab_subscriptions.push((pane_id, sub));

            let dragged_node = self
                .tab_splits
                .remove(&primary_id)
                .map_or_else(|| SplitNode::Leaf(primary), |s| s.root);
            let new_node = SplitNode::Leaf(new_pane.clone());
            let (first, second) = if dragged_first {
                (dragged_node, new_node)
            } else {
                (new_node, dragged_node)
            };
            let root = SplitNode::Split {
                axis,
                ratio: 0.5,
                first: Box::new(first),
                second: Box::new(second),
            };
            let next_primary = root.first_leaf().clone();
            let next_primary_id = next_primary.read(cx).id;
            self.tabs[dragged_idx] = next_primary;
            self.tab_splits.insert(
                next_primary_id,
                TabSplitState {
                    root,
                    focused_pane_id: pane_id,
                },
            );
            self.view_mode = ViewMode::Terminal;
            self.select_tab(dragged_idx, window, cx);
            new_pane.read(cx).focus_handle.clone().focus(window, cx);
            cx.notify();
            return;
        }

        let partner_idx =
            if dragged_idx != self.active_index && visible.contains(&self.active_index) {
                self.active_index
            } else {
                let pos = visible.iter().position(|&i| i == dragged_idx).unwrap_or(0);
                visible[(pos + 1) % visible.len()]
            };
        if partner_idx == dragged_idx {
            return;
        }

        let lo = dragged_idx.min(partner_idx);
        let hi = dragged_idx.max(partner_idx);
        let hi_tab = self.tabs.remove(hi);
        let lo_tab = self.tabs.remove(lo);
        let (dragged_tab, partner_tab) = if dragged_idx < partner_idx {
            (lo_tab, hi_tab)
        } else {
            (hi_tab, lo_tab)
        };
        let dragged_id = dragged_tab.read(cx).id;
        let partner_id = partner_tab.read(cx).id;
        let dragged_focus_id = self
            .tab_splits
            .get(&dragged_id)
            .map_or(dragged_id, |s| s.focused_pane_id);

        let dragged_node = self
            .tab_splits
            .remove(&dragged_id)
            .map_or_else(|| SplitNode::Leaf(dragged_tab.clone()), |s| s.root);
        let partner_node = self
            .tab_splits
            .remove(&partner_id)
            .map_or_else(|| SplitNode::Leaf(partner_tab), |s| s.root);

        let (first, second) = if dragged_first {
            (dragged_node, partner_node)
        } else {
            (partner_node, dragged_node)
        };
        let root = SplitNode::Split {
            axis,
            ratio: 0.5,
            first: Box::new(first),
            second: Box::new(second),
        };
        let new_primary = root.first_leaf().clone();
        let new_primary_id = new_primary.read(cx).id;
        self.tabs.insert(lo, new_primary);
        self.tab_splits.insert(
            new_primary_id,
            TabSplitState {
                root,
                focused_pane_id: dragged_focus_id,
            },
        );
        self.view_mode = ViewMode::Terminal;
        self.select_tab(lo, window, cx);
        dragged_tab.read(cx).focus_handle.clone().focus(window, cx);
        cx.notify();
    }

    fn on_window_mouse_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.resize_drag.as_ref() else {
            return;
        };
        match drag.clone() {
            ResizeDrag::SidebarWidth {
                start_x,
                start_width,
            } => {
                let dx = f32::from(event.position.x) - start_x;
                self.ai_panel.sidebar_width = (start_width + dx).clamp(200.0, 520.0);
                cx.notify();
            }
            ResizeDrag::SkillsHeight {
                start_y,
                start_height,
            } => {
                let dy = f32::from(event.position.y) - start_y;
                self.ai_panel.skills_height = (start_height - dy).clamp(110.0, 460.0);
                cx.notify();
            }
            ResizeDrag::SplitRatio {
                tab_id,
                path,
                axis,
                start_pos,
                start_ratio,
                container_extent,
            } => {
                let cur = match axis {
                    SplitAxis::Vertical => f32::from(event.position.x),
                    SplitAxis::Horizontal => f32::from(event.position.y),
                };
                let delta = cur - start_pos;
                let next_ratio =
                    (start_ratio + delta / container_extent.max(120.0)).clamp(0.15, 0.85);
                if let Some(split) = self.tab_splits.get_mut(&tab_id)
                    && split.root.set_ratio_at_path(&path, next_ratio)
                {
                    cx.notify();
                }
            }
        }
    }

    fn on_window_mouse_up(
        &mut self,
        _event: &gpui::MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.resize_drag.take() else {
            return;
        };
        match drag {
            ResizeDrag::SidebarWidth { .. } => {
                let cfg = &mut cx.global_mut::<AppState>().ai_context_config;
                cfg.sidebar_width = self.ai_panel.sidebar_width.clamp(200.0, 520.0);
                cfg.save();
            }
            ResizeDrag::SkillsHeight { .. } => {
                let cfg = &mut cx.global_mut::<AppState>().ai_context_config;
                cfg.skills_height = self.ai_panel.skills_height.clamp(110.0, 460.0);
                cfg.save();
            }
            ResizeDrag::SplitRatio { .. } => {}
        }
        cx.notify();
    }

    fn on_tab_event(
        &mut self,
        entity: &Entity<TermTab>,
        event: &TermTabEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_id = entity.read(cx).id;
        let Some(owner_idx) = self.tab_index_for_pane(tab_id, cx) else {
            return;
        };
        match event {
            TermTabEvent::TitleChanged | TermTabEvent::StateChanged => {
                let owner_tab_id = self.tabs[owner_idx].read(cx).id;
                if tab_id == owner_tab_id {
                    self.sync_tab_to_workspace_history(owner_tab_id, cx);
                }
                if self
                    .visible_current_tab(cx)
                    .is_some_and(|t| t.read(cx).id == owner_tab_id)
                {
                    self.update_window_title(window, cx);
                }
                cx.notify();
            }
            TermTabEvent::Bell => {
                let is_focused = self
                    .active_focused_pane(cx)
                    .is_some_and(|t| t.read(cx).id == tab_id);
                if is_focused && window.is_window_active() {
                    self.trigger_bell_flash(cx);
                } else {
                    entity.update(cx, |t, cx| {
                        t.needs_attention = true;
                        t.refresh_activity(cx);
                    });
                    cx.notify();
                }
            }
            TermTabEvent::Closed => {
                if self.close_pane_by_id(tab_id, window, cx) {
                    return;
                }
                if let Some(idx) = self.tabs.iter().position(|t| t.read(cx).id == tab_id) {
                    self.finalize_close_tab(idx, window, cx);
                }
            }
            TermTabEvent::NewTab => {
                let (ctx_id, tab_cwd) = {
                    let t = entity.read(cx);
                    (
                        t.ai_context_id.clone(),
                        t.current_directory().to_string_lossy().into_owned(),
                    )
                };
                if let Some(cid) = ctx_id {
                    let ctx_meta = self
                        .ai_panel
                        .catalog
                        .contexts
                        .iter()
                        .find(|c| c.id == cid)
                        .cloned();
                    let title = ctx_meta
                        .as_ref()
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "Session".to_string());
                    let color = ctx_meta.map(|c| c.color);
                    self.open_ai_context_tab_in_window(
                        cid, title, color, &tab_cwd, None, true, None, window, cx,
                    );
                } else {
                    self.new_tab(None, Some(&tab_cwd), None, false, window, cx);
                }
            }
            TermTabEvent::NewWindow => {
                let cwd = self.visible_current_tab(cx).map(|t| {
                    t.read(cx)
                        .current_directory()
                        .to_string_lossy()
                        .into_owned()
                });
                spawn_new_window(None, cwd, None, cx);
            }
            TermTabEvent::SplitVertical => {
                self.split_active_pane(SplitAxis::Vertical, window, cx);
            }
            TermTabEvent::SplitHorizontal => {
                self.split_active_pane(SplitAxis::Horizontal, window, cx);
            }
            TermTabEvent::ClosePane => {
                if !self.close_pane_by_id(tab_id, window, cx)
                    && let Some(idx) = self.tabs.iter().position(|t| t.read(cx).id == tab_id)
                {
                    self.request_close_tab(idx, window, cx);
                }
            }
            TermTabEvent::ZoomStep(step) => {
                self.zoom_step(*step, cx);
            }
        }
    }

    fn trigger_bell_flash(&mut self, cx: &mut Context<Self>) {
        self.bell_flash = true;
        self.bell_generation += 1;
        let generation = self.bell_generation;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.bell_generation == generation {
                    this.bell_flash = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn select_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        if let Some(curr) = self.current_tab() {
            let curr_id = curr.read(cx).id;
            if curr_id != self.tabs[idx].read(cx).id {
                self.previous_tab_id = Some(curr_id);
            }
        }
        self.active_index = idx;
        let tab = self.tabs[idx].clone();
        tab.update(cx, |t, cx| {
            t.needs_attention = false;
            t.refresh_activity(cx);
        });
        self.focus_active_terminal(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub fn toggle_pin_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter().find(|t| t.read(cx).id == tab_id).cloned() {
            tab.update(cx, |t, _| t.pinned = !t.pinned);
            self.sync_tab_to_workspace_history(tab_id, cx);
            cx.notify();
        }
    }

    pub fn sync_tab_to_workspace_history(&self, tab_id: u64, cx: &mut gpui::App) {
        let Some(tab) = self.tabs.iter().find(|t| t.read(cx).id == tab_id) else {
            return;
        };
        let t = tab.read(cx);
        let Some(context_id) = t.ai_context_id.clone() else {
            return;
        };
        let Some(ws_id) = t.workspace_session_id.clone() else {
            return;
        };
        let cwd = t.current_directory().to_string_lossy().into_owned();
        let context_path = self
            .ai_panel
            .catalog
            .contexts
            .iter()
            .find(|c| c.id == context_id)
            .map(|c| c.path.to_string_lossy().into_owned())
            .unwrap_or_else(|| cwd.clone());
        let existing_created = cx
            .global::<AppState>()
            .workspace_sessions
            .get(&ws_id)
            .map_or_else(now_ms, |r| r.created_at_ms);
        let record = WorkspaceSessionRecord {
            id: ws_id,
            context_id,
            context_path,
            cwd,
            title: t.title.clone(),
            custom_title: t.custom_title.clone(),
            color: t.custom_color.map(|c| c.as_str().to_string()),
            pinned: t.pinned,
            subtopic: t.subtopic.clone(),
            agent_profile: t.agent_profile,
            agent_session_id: t.agent_session_id.clone(),
            created_at_ms: existing_created,
            last_active_at_ms: now_ms(),
        };
        cx.global_mut::<AppState>()
            .workspace_sessions
            .upsert(record);
    }

    pub fn sync_all_context_tabs_to_workspace_history(&self, cx: &mut gpui::App) {
        let ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.read(cx).ai_context_id.is_some())
            .map(|t| t.read(cx).id)
            .collect();
        for tab_id in ids {
            self.sync_tab_to_workspace_history(tab_id, cx);
        }
    }

    pub fn set_session_subtopic(
        &mut self,
        tab_id: Option<u64>,
        session_id: Option<String>,
        subtopic: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let normalized = normalize_subtopic(subtopic.as_deref());
        let mut ws_id = session_id;
        if let Some(tid) = tab_id
            && let Some(tab) = self.tabs.iter().find(|t| t.read(cx).id == tid).cloned()
        {
            ws_id = tab.update(cx, |t, _| {
                t.subtopic = normalized.clone();
                t.workspace_session_id.clone()
            });
        }
        if let Some(id) = ws_id {
            cx.global_mut::<AppState>()
                .workspace_sessions
                .set_subtopic(&id, normalized);
            notify_all_windows_workspace_sessions(cx);
        }
        cx.notify();
    }

    pub fn resume_workspace_session(
        &mut self,
        session_id: String,
        fork: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rec) = cx
            .global::<AppState>()
            .workspace_sessions
            .get(&session_id)
            .cloned()
        else {
            return;
        };

        if !fork
            && let Some(live_idx) = self
                .tabs
                .iter()
                .position(|t| t.read(cx).workspace_session_id.as_deref() == Some(&session_id))
        {
            self.ai_panel.selected_context_id = Some(rec.context_id.clone());
            self.ai_panel.collapsed_contexts.remove(&rec.context_id);
            self.view_mode = ViewMode::Terminal;
            self.select_tab(live_idx, window, cx);
            return;
        }

        let target_id = if fork {
            WorkspaceSessionsStore::generate_id()
        } else {
            rec.id.clone()
        };
        let command =
            build_resume_command(rec.agent_profile, rec.agent_session_id.as_deref(), fork);
        let fallback_color = self
            .ai_panel
            .catalog
            .contexts
            .iter()
            .find(|c| c.id == rec.context_id)
            .map(|c| c.color);
        let color = rec.parsed_color().or(fallback_color);
        let custom_title = if fork {
            Some(format!("{} (branch)", rec.display_title()))
        } else {
            rec.custom_title.clone()
        };
        let cwd = if Path::new(&rec.cwd).is_dir() {
            rec.cwd.clone()
        } else if Path::new(&rec.context_path).is_dir() {
            rec.context_path.clone()
        } else {
            home_dir().to_string_lossy().into_owned()
        };

        self.ai_panel.selected_context_id = Some(rec.context_id.clone());
        self.ai_panel.collapsed_contexts.remove(&rec.context_id);
        self.view_mode = ViewMode::Terminal;
        self.open_ai_context_tab_with_init(
            AiContextTabInit {
                context_id: rec.context_id,
                title: Some(rec.title),
                color,
                command,
                submit: true,
                draft: None,
                workspace_session_id: Some(target_id),
                agent_profile: rec.agent_profile,
                agent_session_id: if fork { None } else { rec.agent_session_id },
                subtopic: rec.subtopic,
                pinned: !fork && rec.pinned,
                custom_title,
            },
            &cwd,
            window,
            cx,
        );
        self.start_ai_skills_scan(cx);
    }

    pub fn delete_workspace_session(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(cust) = &self.customize
            && cust.workspace_session_id.as_deref() == Some(session_id.as_str())
        {
            self.customize = None;
        }
        let matching_indices: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let tr = t.read(cx);
                (tr.workspace_session_id.as_deref() == Some(session_id.as_str()))
                    .then_some((i, tr.id))
            })
            .map(|(i, tid)| {
                self.deleting_tab_ids.insert(tid);
                i
            })
            .collect();
        for idx in matching_indices.into_iter().rev() {
            self.finalize_close_tab(idx, window, cx);
        }
        cx.global_mut::<AppState>()
            .workspace_sessions
            .remove(&session_id);
        notify_all_windows_workspace_sessions(cx);
        cx.notify();
    }

    pub fn delete_live_session_by_tab_id(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.tabs.iter().position(|t| t.read(cx).id == tab_id) else {
            return;
        };
        let ws_id = self.tabs[idx].read(cx).workspace_session_id.clone();
        self.deleting_tab_ids.insert(tab_id);
        self.finalize_close_tab(idx, window, cx);
        if let Some(id) = ws_id {
            cx.global_mut::<AppState>().workspace_sessions.remove(&id);
            notify_all_windows_workspace_sessions(cx);
        }
        cx.notify();
    }

    pub fn clear_saved_history_for_context(&mut self, context_id: &str, cx: &mut Context<Self>) {
        let active_ids: HashSet<String> = self
            .tabs
            .iter()
            .filter_map(|t| t.read(cx).workspace_session_id.clone())
            .collect();
        cx.global_mut::<AppState>()
            .workspace_sessions
            .remove_dormant_for_context(context_id, &active_ids);
        notify_all_windows_workspace_sessions(cx);
        cx.notify();
    }

    pub fn open_context_menu(
        &mut self,
        target: ContextMenuTarget,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.menu_open = false;
        self.customize = None;
        self.ai_panel.roots_popover_open = false;
        self.context_menu = Some(WindowContextMenu { position, target });
        cx.notify();
    }

    pub fn focus_active_terminal(&self, window: &mut Window, cx: &mut gpui::App) {
        if self.view_mode != ViewMode::Terminal
            || self.customize.is_some()
            || self.close_confirm.is_some()
            || self.menu_open
            || self.context_menu.is_some()
            || self.ai_panel.has_blocking_overlay()
        {
            return;
        }
        if let Some(pane) = self.active_focused_pane(cx) {
            let focus = pane.read(cx).focus_handle.clone();
            focus.focus(window, cx);
        } else {
            self.focus_handle.focus(window, cx);
        }
    }

    pub fn update_window_title(&self, window: &mut Window, cx: &gpui::App) {
        if let Some(tab) = self.visible_current_tab(cx) {
            window.set_window_title(&tab.read(cx).window_title);
        } else if let Some(ctx) = self.ai_panel.active_context() {
            window.set_window_title(&ctx.name);
        } else {
            window.set_window_title("Velocitty");
        }
    }

    pub fn request_close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(idx).cloned() else {
            return;
        };
        if tab.read(cx).closing {
            return;
        }
        let has_busy = self.all_panes_for_tab(&tab, cx).into_iter().any(|p| {
            let t = p.read(cx);
            t.session_state.kind != SessionKind::Idle && !t.shell_exited
        });
        if has_busy {
            self.close_confirm = Some(CloseConfirm::Tab(idx));
            cx.notify();
            return;
        }
        self.finalize_close_tab(idx, window, cx);
    }

    pub(crate) fn finalize_close_tab(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if idx >= self.tabs.len() {
            return;
        }
        let pre_close_tab_id = self.tabs[idx].read(cx).id;
        if !self.deleting_tab_ids.remove(&pre_close_tab_id) {
            self.sync_tab_to_workspace_history(pre_close_tab_id, cx);
        }
        let tab = self.tabs.remove(idx);
        let tab_id = tab.read(cx).id;
        let extra_panes: Vec<Entity<TermTab>> = self
            .tab_splits
            .remove(&tab_id)
            .map(|split| {
                let mut leaves = Vec::new();
                split.root.collect_leaves(&mut leaves);
                leaves
            })
            .unwrap_or_default();
        let mut closed_ids = vec![tab_id];
        for pane in extra_panes {
            let pid = pane.read(cx).id;
            if pid != tab_id {
                closed_ids.push(pid);
                pane.update(cx, |t, _| {
                    t.closing = true;
                    t.backend.hangup();
                });
            }
        }
        self.tab_subscriptions
            .retain(|(id, _)| !closed_ids.contains(id));

        let entry_id_and_snap = tab.update(cx, |t, _| {
            t.closing = true;
            let eid = t.custom_entry_id.take();
            let snap = eid.map(|_| t.snapshot());
            t.backend.hangup();
            (eid, snap)
        });
        if let (Some(eid), Some(snap)) = entry_id_and_snap {
            cx.global_mut::<AppState>()
                .custom_tabs
                .close(Some(eid), snap);
            notify_all_windows_custom_tabs(cx);
        }

        if let Some(cust) = &self.customize
            && cust.tab_id == Some(tab_id)
        {
            self.customize = None;
        }

        if self.tabs.is_empty() {
            self.force_close = true;
            window.remove_window();
            return;
        }

        let visible = self.visible_tab_indices(cx);
        if visible.is_empty() {
            if self.active_index >= self.tabs.len() {
                self.active_index = self.tabs.len() - 1;
            }
            self.focus_active_terminal(window, cx);
            self.update_window_title(window, cx);
            cx.notify();
            return;
        }

        if let Some(next_visible) = visible
            .iter()
            .copied()
            .find(|&v| v >= idx)
            .or_else(|| visible.last().copied())
        {
            self.select_tab(next_visible, window, cx);
        }
    }

    pub fn hangup_all_tabs(&mut self, cx: &mut Context<Self>) {
        let all_tabs = self.tabs.clone();
        for tab in &all_tabs {
            for pane in self.all_panes_for_tab(tab, cx) {
                pane.update(cx, |t, _| {
                    t.closing = true;
                    t.backend.hangup();
                });
            }
        }
    }

    pub fn record_all_tabs(&mut self, cx: &mut Context<Self>) {
        self.sync_all_context_tabs_to_workspace_history(cx);
        for tab in self.tabs.iter().rev() {
            let (eid, snap) = tab.update(cx, |t, _| {
                let eid = t.custom_entry_id.take();
                let snap = eid.map(|_| t.snapshot());
                (eid, snap)
            });
            if let (Some(eid), Some(snap)) = (eid, snap) {
                cx.global_mut::<AppState>()
                    .custom_tabs
                    .close(Some(eid), snap);
            }
        }
        notify_all_windows_custom_tabs(cx);
    }

    fn handle_window_close_request(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.force_close {
            return true;
        }
        let has_busy = self.tabs.iter().any(|tab| {
            self.all_panes_for_tab(tab, cx)
                .into_iter()
                .any(|p| p.read(cx).session_state.kind != SessionKind::Idle)
        });
        if !has_busy {
            self.record_all_tabs(cx);
            self.hangup_all_tabs(cx);
            return true;
        }
        self.close_confirm = Some(CloseConfirm::Window);
        cx.notify();
        false
    }

    pub fn apply_appearance(&mut self, appearance: gpui::WindowAppearance, cx: &mut Context<Self>) {
        let scheme = cx.global::<AppState>().scheme_for(appearance);
        self.scheme = scheme.clone();
        self.ai_panel.sync_input_colors(&scheme, cx);
        for tab in self.tabs.clone() {
            for pane in self.all_panes_for_tab(&tab, cx) {
                pane.update(cx, |t, cx| t.apply_scheme(scheme.clone(), cx));
            }
        }
        cx.notify();
    }

    pub fn on_settings_updated(&mut self, cx: &mut Context<Self>) {
        let (settings, scheme) = {
            let state = cx.global::<AppState>();
            (state.settings.clone(), state.scheme_for_app(cx))
        };
        self.scheme = scheme.clone();
        self.ai_panel.sync_input_colors(&scheme, cx);
        for tab in self.tabs.clone() {
            for pane in self.all_panes_for_tab(&tab, cx) {
                pane.update(cx, |t, cx| {
                    t.apply_settings(settings.clone(), cx);
                    t.apply_scheme(scheme.clone(), cx);
                });
            }
        }
        cx.notify();
    }

    pub fn on_custom_tabs_updated(&mut self, cx: &mut Context<Self>) {
        let entries_empty = cx.global::<AppState>().custom_tabs.entries.is_empty();
        if entries_empty && self.view_mode == ViewMode::CustomTabs {
            self.view_mode = ViewMode::Terminal;
        }
        cx.notify();
    }

    fn sync_scheme_with_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        let next = cx.global::<AppState>().scheme_for(window.appearance());
        if next.background != self.scheme.background
            || next.titlebar != self.scheme.titlebar
            || next.foreground != self.scheme.foreground
        {
            self.scheme = next.clone();
            for tab in &self.tabs {
                tab.update(cx, |t, cx| t.apply_scheme(next.clone(), cx));
            }
        }
    }

    fn zoom_step(&mut self, step: i32, cx: &mut Context<Self>) {
        let next_zoom = {
            let state = cx.global_mut::<AppState>();
            let z = state.settings.next_zoom(step);
            state.settings.zoom = z;
            z
        };
        notify_all_windows_settings(cx);
        if let Some(tab) = self.current_tab().cloned() {
            tab.update(cx, |t, cx| {
                t.show_hud(format!("{}%", (next_zoom * 100.0).round() as i32), cx);
            });
        }
    }

    pub fn save_tab_customization(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.iter().find(|t| t.read(cx).id == tab_id).cloned() else {
            return;
        };
        if tab.read(cx).ai_context_id.is_some() {
            self.sync_tab_to_workspace_history(tab_id, cx);
            return;
        }
        let (should_save, eid, snap) = tab.update(cx, |t, _| {
            let should = t.custom_entry_id.is_some()
                || t.custom_title.is_some()
                || t.custom_color.is_some()
                || t.run_command.is_some()
                || t.startup;
            (should, t.custom_entry_id, t.snapshot())
        });
        if should_save {
            let new_id = cx.global_mut::<AppState>().custom_tabs.save_open(eid, snap);
            tab.update(cx, |t, _| t.custom_entry_id = Some(new_id));
            notify_all_windows_custom_tabs(cx);
        }
    }

    pub(crate) fn open_customize_for_tab(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(existing) = &self.customize
            && existing.tab_id == Some(tab_id)
        {
            self.customize = None;
            self.focus_active_terminal(window, cx);
            cx.notify();
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.read(cx).id == tab_id).cloned() else {
            return;
        };
        let (title_val, current_title, cmd_val, subtopic_val) = {
            let t = tab.read(cx);
            (
                t.custom_title.clone().unwrap_or_default(),
                t.title.clone(),
                t.run_command.clone().unwrap_or_default(),
                t.subtopic.clone().unwrap_or_default(),
            )
        };
        let weak = cx.weak_entity();
        let fg = self.scheme.titlebar_text.to_hsla();
        let bg = self.scheme.background.to_hsla();
        let border = self.scheme.titlebar_text.to_rgba(0.22);
        let focus_border = self.scheme.remote.to_hsla();
        let name_placeholder = if current_title.trim().is_empty() {
            tr("Name").to_string()
        } else {
            current_title
        };

        let name_input = cx.new(|cx| {
            let mut input = TextInput::new(name_placeholder, cx).with_text(title_val);
            input.apply_colors(fg, bg, border, focus_border);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(tab) =
                                this.tabs.iter().find(|t| t.read(cx).id == tab_id).cloned()
                            {
                                tab.update(cx, |t, cx| {
                                    t.custom_title = if text.trim().is_empty() {
                                        None
                                    } else {
                                        Some(text)
                                    };
                                    t.recompute_titles(cx);
                                });
                                this.save_tab_customization(tab_id, cx);
                                cx.notify();
                            }
                        });
                    }
                })
                .on_submit({
                    let weak = weak.clone();
                    move |_, _, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
        });

        let subtopic_input = cx.new(|cx| {
            let mut input =
                TextInput::new("Subtopic / theme (optional)...", cx).with_text(subtopic_val);
            input.apply_colors(fg, bg, border, focus_border);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.set_session_subtopic(Some(tab_id), None, Some(text), cx);
                        });
                    }
                })
                .on_submit({
                    let weak = weak.clone();
                    move |_, _, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
        });

        let command_input = cx.new(|cx| {
            let mut input = TextInput::new(tr("Command to run"), cx).with_text(cmd_val);
            input.apply_colors(fg, bg, border, focus_border);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.trim().to_string();
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(tab) =
                                this.tabs.iter().find(|t| t.read(cx).id == tab_id).cloned()
                            {
                                tab.update(cx, |t, _| {
                                    t.run_command = if text.is_empty() { None } else { Some(text) };
                                });
                                this.save_tab_customization(tab_id, cx);
                                cx.notify();
                            }
                        });
                    }
                })
                .on_submit({
                    let weak = weak.clone();
                    move |_, _, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
        });

        let focus = name_input.read(cx).focus_handle.clone();
        self.menu_open = false;
        self.customize = Some(CustomizeState {
            tab_id: Some(tab_id),
            workspace_session_id: None,
            name_input,
            subtopic_input,
            command_input,
        });
        focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn open_customize_for_saved_session(
        &mut self,
        session_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(existing) = &self.customize
            && existing.workspace_session_id.as_deref() == Some(session_id.as_str())
        {
            self.customize = None;
            self.focus_active_terminal(window, cx);
            cx.notify();
            return;
        }
        let Some(rec) = cx
            .global::<AppState>()
            .workspace_sessions
            .get(&session_id)
            .cloned()
        else {
            return;
        };
        let weak = cx.weak_entity();
        let fg = self.scheme.titlebar_text.to_hsla();
        let bg = self.scheme.background.to_hsla();
        let border = self.scheme.titlebar_text.to_rgba(0.22);
        let focus_border = self.scheme.remote.to_hsla();

        let sid_name = session_id.clone();
        let name_input = cx.new(|cx| {
            let mut input = TextInput::new(rec.title.clone(), cx)
                .with_text(rec.custom_title.clone().unwrap_or_default());
            input.apply_colors(fg, bg, border, focus_border);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.to_string();
                        let sid = sid_name.clone();
                        let _ = weak.update(cx, |_this, cx| {
                            cx.global_mut::<AppState>().workspace_sessions.rename(
                                &sid,
                                Some(text),
                                None,
                            );
                            notify_all_windows_workspace_sessions(cx);
                            cx.notify();
                        });
                    }
                })
                .on_submit({
                    let weak = weak.clone();
                    move |_, _, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
        });

        let sid_sub = session_id.clone();
        let subtopic_input = cx.new(|cx| {
            let mut input = TextInput::new("Subtopic / theme (optional)...", cx)
                .with_text(rec.subtopic.clone().unwrap_or_default());
            input.apply_colors(fg, bg, border, focus_border);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let text = text.to_string();
                        let sid = sid_sub.clone();
                        let _ = weak.update(cx, |this, cx| {
                            this.set_session_subtopic(None, Some(sid), Some(text), cx);
                        });
                    }
                })
                .on_submit({
                    let weak = weak.clone();
                    move |_, _, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.customize = None;
                            this.focus_active_terminal(window, cx);
                            cx.notify();
                        });
                    }
                })
        });

        let command_input = cx.new(|cx| TextInput::new("", cx));
        let focus = name_input.read(cx).focus_handle.clone();
        self.menu_open = false;
        self.customize = Some(CustomizeState {
            tab_id: None,
            workspace_session_id: Some(session_id),
            name_input,
            subtopic_input,
            command_input,
        });
        focus.focus(window, cx);
        cx.notify();
    }

    fn toggle_custom_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view_mode == ViewMode::CustomTabs {
            self.view_mode = ViewMode::Terminal;
            self.focus_active_terminal(window, cx);
        } else if !cx.global::<AppState>().custom_tabs.entries.is_empty() {
            self.view_mode = ViewMode::CustomTabs;
            self.menu_open = false;
            self.customize = None;
            self.selected_custom_ids.clear();
        }
        cx.notify();
    }

    pub fn toggle_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view_mode == ViewMode::Overview {
            self.view_mode = ViewMode::Terminal;
            self.focus_active_terminal(window, cx);
        } else {
            self.view_mode = ViewMode::Overview;
            self.menu_open = false;
            self.customize = None;
        }
        cx.notify();
    }

    fn open_selected_custom_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries: Vec<CustomTabEntry> = {
            let state = cx.global::<AppState>();
            state
                .custom_tabs
                .entries
                .iter()
                .filter(|e| {
                    self.selected_custom_ids.contains(&e.id) && !state.is_entry_open(e.id, cx)
                })
                .cloned()
                .collect()
        };
        self.selected_custom_ids.clear();
        self.view_mode = ViewMode::Terminal;
        let first_idx = self.tabs.len();
        for entry in &entries {
            let cwd = existing_directory(Some(&entry.cwd))
                .to_string_lossy()
                .into_owned();
            self.new_tab(None, Some(&cwd), Some(entry), true, window, cx);
        }
        if !entries.is_empty() && first_idx < self.tabs.len() {
            self.select_tab(first_idx, window, cx);
        } else {
            self.focus_active_terminal(window, cx);
        }
        cx.notify();
    }

    fn remove_custom_entry(&mut self, entry_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let open_idx = self
            .tabs
            .iter()
            .position(|t| t.read(cx).custom_entry_id == Some(entry_id));
        if let Some(idx) = open_idx {
            self.tabs[idx].update(cx, |t, _| t.custom_entry_id = None);
        }
        cx.global_mut::<AppState>().custom_tabs.remove(entry_id);
        self.selected_custom_ids.remove(&entry_id);
        notify_all_windows_custom_tabs(cx);
        if let Some(idx) = open_idx {
            self.request_close_tab(idx, window, cx);
        }
        cx.notify();
    }

    fn move_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let active_id = self.current_tab().map(|t| t.read(cx).id);
        let item = self.tabs.remove(from);
        self.tabs.insert(to, item);
        if let Some(aid) = active_id
            && let Some(new_active) = self.tabs.iter().position(|t| t.read(cx).id == aid)
        {
            self.active_index = new_active;
        }
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.handle_ai_modal_key(event, window, cx) {
            return;
        }
        if event.keystroke.key == "escape" {
            if self.close_confirm.is_some() {
                self.close_confirm = None;
                self.focus_active_terminal(window, cx);
                cx.notify();
                return;
            }
            if self.customize.is_some() {
                self.customize = None;
                self.focus_active_terminal(window, cx);
                cx.notify();
                return;
            }
            if self.context_menu.is_some() {
                self.context_menu = None;
                self.focus_active_terminal(window, cx);
                cx.notify();
                return;
            }
            if self.menu_open {
                self.menu_open = false;
                self.focus_active_terminal(window, cx);
                cx.notify();
                return;
            }
            if self.view_mode != ViewMode::Terminal {
                self.view_mode = ViewMode::Terminal;
                self.focus_active_terminal(window, cx);
                cx.notify();
            }
        }
    }

    fn render_window_control_buttons(
        &self,
        buttons: &[Option<WindowButton>],
        header_fg: gpui::Hsla,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let controls = window.window_controls();
        let is_maximized = window.is_maximized();
        let win_btn = |id: &'static str, icon_path: &'static str| {
            div()
                .id(id)
                .occlude()
                .h(px(28.0))
                .w(px(28.0))
                .rounded_md()
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(header_fg.opacity(0.14)))
                .child(svg().path(icon_path).size(px(14.0)).text_color(header_fg))
        };
        let mut out = Vec::new();

        for btn in buttons.iter().flatten() {
            match btn {
                WindowButton::Minimize => {
                    if !controls.minimize || !window.is_minimizable() {
                        continue;
                    }
                    out.push(
                        win_btn("win-ctrl-minimize", "icons/window-minimize.svg")
                            .on_click(cx.listener(|_, _, window, _| {
                                window.minimize_window();
                            }))
                            .into_any_element(),
                    );
                }
                WindowButton::Maximize => {
                    if !controls.maximize || !window.is_resizable() {
                        continue;
                    }
                    let icon = if is_maximized {
                        "icons/window-restore.svg"
                    } else {
                        "icons/window-maximize.svg"
                    };
                    out.push(
                        win_btn("win-ctrl-maximize", icon)
                            .on_click(cx.listener(|_, _, window, _| {
                                window.zoom_window();
                            }))
                            .into_any_element(),
                    );
                }
                WindowButton::Close => {
                    out.push(
                        win_btn("win-ctrl-close", "icons/close.svg")
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.handle_window_close_request(window, cx) {
                                    window.remove_window();
                                }
                            }))
                            .into_any_element(),
                    );
                }
            }
        }
        out
    }

    fn render_resize_handles(&self, tiling: Tiling) -> Vec<AnyElement> {
        let edge_size = px(4.0);
        let corner_size = px(8.0);

        let make_handle = |id: &'static str, edge: ResizeEdge, cursor: CursorStyle| {
            div()
                .id(id)
                .occlude()
                .absolute()
                .cursor(cursor)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(edge);
                })
        };

        let mut handles = Vec::new();
        if !tiling.top {
            handles.push(
                make_handle("win-resize-top", ResizeEdge::Top, CursorStyle::ResizeUpDown)
                    .top_0()
                    .left(corner_size)
                    .right(corner_size)
                    .h(edge_size)
                    .into_any_element(),
            );
        }
        if !tiling.bottom {
            handles.push(
                make_handle(
                    "win-resize-bottom",
                    ResizeEdge::Bottom,
                    CursorStyle::ResizeUpDown,
                )
                .bottom_0()
                .left(corner_size)
                .right(corner_size)
                .h(edge_size)
                .into_any_element(),
            );
        }
        if !tiling.left {
            handles.push(
                make_handle(
                    "win-resize-left",
                    ResizeEdge::Left,
                    CursorStyle::ResizeLeftRight,
                )
                .left_0()
                .top(corner_size)
                .bottom(corner_size)
                .w(edge_size)
                .into_any_element(),
            );
        }
        if !tiling.right {
            handles.push(
                make_handle(
                    "win-resize-right",
                    ResizeEdge::Right,
                    CursorStyle::ResizeLeftRight,
                )
                .right_0()
                .top(corner_size)
                .bottom(corner_size)
                .w(edge_size)
                .into_any_element(),
            );
        }
        if !tiling.top && !tiling.left {
            handles.push(
                make_handle(
                    "win-resize-top-left",
                    ResizeEdge::TopLeft,
                    CursorStyle::ResizeUpLeftDownRight,
                )
                .top_0()
                .left_0()
                .w(corner_size)
                .h(corner_size)
                .into_any_element(),
            );
        }
        if !tiling.top && !tiling.right {
            handles.push(
                make_handle(
                    "win-resize-top-right",
                    ResizeEdge::TopRight,
                    CursorStyle::ResizeUpRightDownLeft,
                )
                .top_0()
                .right_0()
                .w(corner_size)
                .h(corner_size)
                .into_any_element(),
            );
        }
        if !tiling.bottom && !tiling.left {
            handles.push(
                make_handle(
                    "win-resize-bottom-left",
                    ResizeEdge::BottomLeft,
                    CursorStyle::ResizeUpRightDownLeft,
                )
                .bottom_0()
                .left_0()
                .w(corner_size)
                .h(corner_size)
                .into_any_element(),
            );
        }
        if !tiling.bottom && !tiling.right {
            handles.push(
                make_handle(
                    "win-resize-bottom-right",
                    ResizeEdge::BottomRight,
                    CursorStyle::ResizeUpLeftDownRight,
                )
                .bottom_0()
                .right_0()
                .w(corner_size)
                .h(corner_size)
                .into_any_element(),
            );
        }
        handles
    }

    fn render_headerbar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_tab = self.visible_current_tab(cx).map(|t| t.read(cx));
        let (base_bg, base_fg) = if self.view_mode == ViewMode::Terminal {
            active_tab
                .and_then(|t| t.accent_color())
                .unwrap_or((self.scheme.titlebar, self.scheme.titlebar_text))
        } else {
            (self.scheme.overview_bg, self.scheme.foreground)
        };
        let header_bg = base_bg.to_hsla();
        let header_fg = base_fg.to_hsla();
        let is_running = self.view_mode == ViewMode::Terminal
            && active_tab.is_some_and(|t| t.is_running_highlighted());
        let wash = self.scheme.active_wash();

        let title: SharedString = match self.view_mode {
            ViewMode::Terminal => active_tab
                .map(|t| t.window_title.clone())
                .or_else(|| self.ai_panel.active_context().map(|c| c.name.clone()))
                .unwrap_or_else(|| tr("Terminal").into())
                .into(),
            ViewMode::Overview => tr("View All Tabs").into(),
            ViewMode::CustomTabs => tr("Custom Tabs").into(),
        };

        let session_badge = if self.view_mode == ViewMode::Terminal {
            active_tab.and_then(|t| match t.session_state.kind {
                SessionKind::Remote => Some("SSH"),
                SessionKind::Admin => Some("ROOT"),
                _ => None,
            })
        } else {
            None
        };

        let has_custom_tabs = !cx.global::<AppState>().custom_tabs.entries.is_empty();
        let tab_count = self.tabs.len();
        let is_fullscreen = window.is_fullscreen();
        let is_client_decorated = matches!(window.window_decorations(), Decorations::Client { .. });
        let button_layout = if is_client_decorated && !is_fullscreen {
            cx.button_layout()
        } else {
            None
        };
        let left_win_buttons = button_layout
            .as_ref()
            .map(|l| self.render_window_control_buttons(&l.left, header_fg, window, cx))
            .unwrap_or_default();
        let right_win_buttons = button_layout
            .as_ref()
            .map(|l| self.render_window_control_buttons(&l.right, header_fg, window, cx))
            .unwrap_or_default();
        let left_pad = if cfg!(target_os = "macos") && !is_fullscreen {
            px(78.0)
        } else {
            px(10.0)
        };

        let icon_btn = |id: &'static str, icon_path: &'static str| {
            div()
                .id(id)
                .occlude()
                .h(px(30.0))
                .w(px(30.0))
                .rounded_md()
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(header_fg.opacity(0.14)))
                .child(svg().path(icon_path).size(px(18.0)).text_color(header_fg))
        };

        div()
            .id("headerbar")
            .w_full()
            .h(px(40.0))
            .relative()
            .bg(header_bg)
            .border_b_1()
            .border_color(header_fg.opacity(0.10))
            .flex()
            .items_center()
            .justify_between()
            .pl(left_pad)
            .pr_2p5()
            .when(is_running, |d| d.child(div().absolute().inset_0().bg(wash)))
            .when(self.bell_flash, |d| {
                d.child(div().absolute().inset_0().bg(wash))
                    .child(div().absolute().inset_0().bg(wash))
            })
            .when(is_client_decorated, |d| {
                d.child(
                    div()
                        .id("hdr-drag-bg")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(MouseButton::Left, |event, window, _| {
                            if event.click_count == 2 {
                                window.zoom_window();
                            } else {
                                window.start_window_move();
                            }
                        })
                        .on_mouse_down(MouseButton::Right, |event, window, _| {
                            window.show_window_menu(event.position);
                        }),
                )
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(!left_win_buttons.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_0p5()
                                .mr_1()
                                .children(left_win_buttons),
                        )
                    })
                    .when(self.view_mode != ViewMode::Terminal, |d| {
                        d.child(icon_btn("hdr-back", "icons/back.svg").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.view_mode = ViewMode::Terminal;
                                this.focus_active_terminal(window, cx);
                                cx.notify();
                            },
                        )))
                    })
                    .when(!self.tty_only, |d| {
                        d.child(
                            div()
                                .id("hdr-sidebar-toggle")
                                .occlude()
                                .h(px(30.0))
                                .px_2()
                                .rounded_md()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(self.ai_panel.sidebar_open, |b| {
                                    b.bg(header_fg.opacity(0.16))
                                })
                                .hover(|s| s.bg(header_fg.opacity(0.14)))
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(header_fg)
                                .child("Contexts")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_context_sidebar(window, cx);
                                })),
                        )
                    })
                    .when(has_custom_tabs, |d| {
                        d.child(
                            icon_btn("hdr-custom-tabs", "icons/bookmarks.svg")
                                .when(self.view_mode == ViewMode::CustomTabs, |b| {
                                    b.bg(header_fg.opacity(0.18))
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_custom_tabs(window, cx);
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .overflow_hidden()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(header_fg)
                            .truncate()
                            .child(title),
                    )
                    .when_some(session_badge, |d, badge| {
                        d.child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded_sm()
                                .bg(header_fg.opacity(0.18))
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(header_fg)
                                .child(badge),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .id("hdr-overview")
                            .occlude()
                            .h(px(30.0))
                            .px_2()
                            .rounded_md()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_1p5()
                            .when(self.view_mode == ViewMode::Overview, |b| {
                                b.bg(header_fg.opacity(0.18))
                            })
                            .hover(|s| s.bg(header_fg.opacity(0.14)))
                            .child(
                                svg()
                                    .path("icons/overview.svg")
                                    .size(px(16.0))
                                    .text_color(header_fg),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(header_fg)
                                    .child(format!("{tab_count}")),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_overview(window, cx);
                            })),
                    )
                    .child(icon_btn("hdr-menu", "icons/menu.svg").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.menu_open = !this.menu_open;
                            this.customize = None;
                            cx.notify();
                        },
                    )))
                    .when(is_fullscreen, |d| {
                        d.child(
                            icon_btn("hdr-unfullscreen", "icons/fullscreen-exit.svg").on_click(
                                cx.listener(|_, _, window, _| {
                                    window.toggle_fullscreen();
                                }),
                            ),
                        )
                    })
                    .when(!right_win_buttons.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_0p5()
                                .ml_1()
                                .children(right_win_buttons),
                        )
                    }),
            )
    }

    fn render_tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let tb = self.scheme.titlebar.to_hsla();
        let tf = self.scheme.titlebar_text.to_hsla();
        let wash = self.scheme.active_wash();
        let done_col = self.scheme.custom_color(CustomColor::Green).0.to_hsla();
        let waiting_col = self.scheme.custom_color(CustomColor::Yellow).0.to_hsla();
        let error_col = self.scheme.custom_color(CustomColor::Red).0.to_hsla();
        let (active_pill_bg, active_pill_border) = if self.scheme.is_dark {
            (
                self.scheme
                    .titlebar
                    .mix(self.scheme.foreground, 0.87)
                    .to_hsla(),
                self.scheme
                    .titlebar
                    .mix(self.scheme.foreground, 0.72)
                    .to_hsla(),
            )
        } else {
            (self.scheme.background.to_hsla(), tf.opacity(0.22))
        };

        let visible = self.visible_tab_indices(cx);
        let active_visible = self.visible_current_tab(cx).cloned();
        let has_active_visible = active_visible.is_some();
        let active_tab_id = active_visible.as_ref().map(|t| t.read(cx).id);
        let active_tab_idx =
            active_tab_id.and_then(|aid| self.tabs.iter().position(|t| t.read(cx).id == aid));

        let action_btn = |id: &'static str, icon: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .w(px(22.0))
                .h(px(20.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .bg(tf.opacity(0.08))
                .hover(|s| s.bg(tf.opacity(0.18)))
                .child(svg().path(icon).size(px(12.0)).text_color(tf))
        };

        div()
            .id("tab-bar")
            .debug_selector(|| "tab-bar".into())
            .w_full()
            .h(px(40.0))
            .bg(tb)
            .border_b_1()
            .border_color(tf.opacity(0.10))
            .flex()
            .items_stretch()
            .overflow_hidden()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_stretch()
                    .overflow_hidden()
                    .when(visible.is_empty(), |d| {
                        let ctx_label = self
                            .ai_panel
                            .active_context()
                            .map(|c| format!("{} — no open tabs yet", c.name))
                            .unwrap_or_else(|| "No active tabs".to_string());
                        d.child(
                            div()
                                .flex_1()
                                .px_3()
                                .flex()
                                .items_center()
                                .text_xs()
                                .text_color(tf.opacity(0.55))
                                .child(ctx_label),
                        )
                    })
                    .children(visible.into_iter().enumerate().map(|(pos, idx)| {
                        let entity = &self.tabs[idx];
                        let tab = entity.read(cx);
                        let tab_id = tab.id;
                        let active = idx == self.active_index;
                        let title: SharedString = tab.title.clone().into();
                        let startup = tab.startup;
                        let pinned = tab.pinned;
                        let activity = self.tab_aggregated_activity(entity, cx);
                        let pane_count = self.pane_count_for_tab(tab_id);
                        let accent = tab.accent_color().map(|(bg, _)| bg.to_hsla());
                        let running = tab.is_running_highlighted();
                        let drag_info = DraggedTab { index: idx };

                        let dot_col = match activity {
                            AgentActivity::Idle | AgentActivity::Done => done_col,
                            AgentActivity::Working | AgentActivity::Waiting => waiting_col,
                            AgentActivity::Error => error_col,
                        };
                        let subtitle_col = match activity {
                            AgentActivity::Done => done_col,
                            AgentActivity::Working | AgentActivity::Waiting => waiting_col,
                            AgentActivity::Error => error_col,
                            AgentActivity::Idle => {
                                if active {
                                    tf.opacity(0.58)
                                } else {
                                    tf.opacity(0.45)
                                }
                            }
                        };
                        let shortcut = if pos < 9 {
                            if cfg!(target_os = "macos") {
                                Some(format!("⌘{}", pos + 1))
                            } else {
                                Some(format!("⌥{}", pos + 1))
                            }
                        } else {
                            None
                        };

                        div()
                            .id(("tab-item", tab_id))
                            .debug_selector(move || format!("tab-item-{tab_id}"))
                            .flex_1()
                            .min_w(px(72.0))
                            .h_full()
                            .relative()
                            .cursor_pointer()
                            .when(!active, |d| {
                                d.border_r_1()
                                    .border_color(tf.opacity(0.08))
                                    .hover(|s| s.bg(tf.opacity(0.05)))
                            })
                            .px(if active { px(4.0) } else { px(6.0) })
                            .py(if active { px(4.0) } else { px(2.0) })
                            .flex()
                            .items_center()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_tab(idx, window, cx);
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                                    if ev.click_count == 2 {
                                        this.open_customize_for_tab(tab_id, window, cx);
                                    }
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(move |this, _, window, cx| {
                                    this.request_close_tab(idx, window, cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.open_context_menu(
                                        ContextMenuTarget::Session { tab_id },
                                        ev.position,
                                        cx,
                                    );
                                }),
                            )
                            .on_drag(drag_info, move |info, pos, _, cx| {
                                let label = title.clone();
                                cx.new(move |_| DragTabPreview {
                                    title: label,
                                    pos,
                                    _idx: info.index,
                                })
                            })
                            .on_drop(cx.listener(move |this, dragged: &DraggedTab, _, cx| {
                                this.move_tab(dragged.index, idx, cx);
                            }))
                            .child(
                                div()
                                    .w_full()
                                    .h_full()
                                    .relative()
                                    .overflow_hidden()
                                    .px_2p5()
                                    .when(active, |d| {
                                        d.rounded_lg()
                                            .bg(active_pill_bg)
                                            .border_1()
                                            .border_color(active_pill_border)
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .when(running && !active, |d| {
                                        d.child(div().absolute().inset_0().bg(wash))
                                    })
                                    .when_some(accent, |d, col| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .left_2()
                                                .right_2()
                                                .bottom_0()
                                                .h(px(2.5))
                                                .rounded_full()
                                                .bg(col),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_col()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .max_w_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .gap_1()
                                                    .overflow_hidden()
                                                    .when(pinned, |d| {
                                                        d.child(
                                                            div()
                                                                .text_size(px(10.0))
                                                                .text_color(waiting_col)
                                                                .child("★"),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .line_height(px(14.0))
                                                            .text_color(if active {
                                                                self.scheme.foreground.to_hsla()
                                                            } else {
                                                                tf.opacity(0.62)
                                                            })
                                                            .font_weight(if active || startup {
                                                                gpui::FontWeight::SEMIBOLD
                                                            } else {
                                                                gpui::FontWeight::MEDIUM
                                                            })
                                                            .truncate()
                                                            .child(tab.title.clone()),
                                                    )
                                                    .when(pane_count > 1, |d| {
                                                        d.child(
                                                            div()
                                                                .px_1()
                                                                .rounded_sm()
                                                                .bg(tf.opacity(0.12))
                                                                .text_size(px(9.0))
                                                                .text_color(tf.opacity(0.85))
                                                                .child(format!("⬒ {pane_count}")),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.0))
                                                    .line_height(px(12.0))
                                                    .font_weight(match activity {
                                                        AgentActivity::Idle => {
                                                            gpui::FontWeight::NORMAL
                                                        }
                                                        AgentActivity::Done
                                                        | AgentActivity::Working => {
                                                            gpui::FontWeight::MEDIUM
                                                        }
                                                        AgentActivity::Waiting
                                                        | AgentActivity::Error => {
                                                            gpui::FontWeight::SEMIBOLD
                                                        }
                                                    })
                                                    .text_color(subtitle_col)
                                                    .truncate()
                                                    .child(activity.tab_subtitle()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .w(px(7.0))
                                                    .h(px(7.0))
                                                    .rounded_full()
                                                    .bg(dot_col),
                                            )
                                            .when_some(shortcut, |d, sc| {
                                                d.child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(if active {
                                                            tf.opacity(0.80)
                                                        } else {
                                                            tf.opacity(0.42)
                                                        })
                                                        .child(sc),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id(("tab-close", tab_id))
                                                    .w(px(16.0))
                                                    .h(px(16.0))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .opacity(if active { 0.65 } else { 0.45 })
                                                    .hover(|s| s.opacity(1.0).bg(tf.opacity(0.18)))
                                                    .child(
                                                        svg()
                                                            .path("icons/close.svg")
                                                            .size(px(10.0))
                                                            .text_color(tf),
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.request_close_tab(idx, window, cx);
                                                        },
                                                    )),
                                            ),
                                    ),
                            )
                    })),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .border_l_1()
                    .border_color(tf.opacity(0.10))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        action_btn("canvas-new-shell-btn", "icons/plus.svg").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.new_clean_tab_in_context(None, window, cx);
                            },
                        )),
                    )
                    .when(has_active_visible, |d| {
                        d.child(
                            action_btn("canvas-split-v-btn", "icons/split-vertical.svg").on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.split_active_pane(SplitAxis::Vertical, window, cx);
                                }),
                            ),
                        )
                        .child(
                            action_btn("canvas-split-h-btn", "icons/split-horizontal.svg")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.split_active_pane(SplitAxis::Horizontal, window, cx);
                                })),
                        )
                        .when(!self.tty_only, |d| {
                            d.child(
                                action_btn("canvas-detach-tty-btn", "icons/detach.svg").on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        if let Some(idx) = active_tab_idx {
                                            this.detach_tab_to_tty_window(idx, window, cx);
                                        }
                                    }),
                                ),
                            )
                        })
                        .when(self.tty_only, |d| {
                            d.child(
                                action_btn("canvas-reattach-btn", "icons/reattach.svg").on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        if let Some(idx) = active_tab_idx {
                                            this.reattach_tab_to_main(idx, window, cx);
                                        }
                                    }),
                                ),
                            )
                        })
                    }),
            )
    }

    fn render_main_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bg = self.scheme.titlebar.to_hsla();
        let fg = self.scheme.titlebar_text.to_hsla();
        let border = self.scheme.titlebar_text.to_rgba(0.16);
        let hover_bg = self.scheme.titlebar_text.to_rgba(0.10);
        let active_bg = self.scheme.remote.to_hsla();

        let (scheme_mode, zoom) = {
            let s = &cx.global::<AppState>().settings;
            (s.color_scheme, s.zoom)
        };

        let menu_item = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px_3()
                .py_1p5()
                .rounded_md()
                .cursor_pointer()
                .text_xs()
                .text_color(fg)
                .hover(move |s| s.bg(hover_bg))
                .child(label)
        };

        div()
            .id("main-menu-popover")
            .absolute()
            .top(px(42.0))
            .right(px(10.0))
            .w(px(230.0))
            .p_2()
            .rounded_lg()
            .bg(bg)
            .border_1()
            .border_color(border)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_1p5()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div().flex().gap_1().children(
                    [
                        (ColorScheme::System, "icons/system-style.svg"),
                        (ColorScheme::Light, "icons/light-style.svg"),
                        (ColorScheme::Dark, "icons/dark-style.svg"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(idx, (mode, icon))| {
                        let active = scheme_mode == mode;
                        let icon_col = if active {
                            self.scheme.remote_text.to_hsla()
                        } else {
                            fg
                        };
                        div()
                            .id(("menu-scheme", idx))
                            .flex_1()
                            .py_1p5()
                            .rounded_md()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if active { active_bg } else { fg.opacity(0.08) })
                            .child(svg().path(icon).size(px(14.0)).text_color(icon_col))
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.global_mut::<AppState>().settings.color_scheme = mode;
                                notify_all_windows_settings(cx);
                            }))
                    }),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .id("menu-zoom-out")
                            .w(px(34.0))
                            .py_1()
                            .rounded_md()
                            .bg(fg.opacity(0.08))
                            .hover(|s| s.bg(hover_bg))
                            .cursor_pointer()
                            .text_center()
                            .text_xs()
                            .text_color(fg)
                            .child("−")
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_step(-1, cx))),
                    )
                    .child(
                        div()
                            .id("menu-zoom-reset")
                            .flex_1()
                            .py_1()
                            .rounded_md()
                            .hover(|s| s.bg(hover_bg))
                            .cursor_pointer()
                            .text_center()
                            .text_xs()
                            .text_color(fg)
                            .child(format!("{}%", (zoom * 100.0).round() as i32))
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_step(0, cx))),
                    )
                    .child(
                        div()
                            .id("menu-zoom-in")
                            .w(px(34.0))
                            .py_1()
                            .rounded_md()
                            .bg(fg.opacity(0.08))
                            .hover(|s| s.bg(hover_bg))
                            .cursor_pointer()
                            .text_center()
                            .text_xs()
                            .text_color(fg)
                            .child("+")
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_step(1, cx))),
                    ),
            )
            .child(div().h(px(1.0)).bg(border))
            .child(
                menu_item("menu-new-tab", tr("New Tab")).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.menu_open = false;
                        this.new_tab(None, None, None, false, window, cx);
                    },
                )),
            )
            .child(
                menu_item("menu-new-win", tr("New Window")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.menu_open = false;
                        let cwd = this.visible_current_tab(cx).map(|t| {
                            t.read(cx)
                                .current_directory()
                                .to_string_lossy()
                                .into_owned()
                        });
                        spawn_new_window(None, cwd, None, cx);
                        cx.notify();
                    },
                )),
            )
            .child(div().h(px(1.0)).bg(border))
            .child(
                menu_item("menu-prefs", tr("Preferences")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.menu_open = false;
                        open_preferences_window(cx);
                        cx.notify();
                    },
                )),
            )
            .child(
                menu_item("menu-shortcuts", tr("Keyboard Shortcuts")).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.menu_open = false;
                        open_shortcuts_window(cx);
                        cx.notify();
                    },
                )),
            )
            .child(
                menu_item("menu-about", tr("About")).on_click(cx.listener(|this, _, _, cx| {
                    this.menu_open = false;
                    open_about_window(cx);
                    cx.notify();
                })),
            )
    }

    fn render_customize_popover(
        &self,
        cust: &CustomizeState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (active_color, startup, pinned, is_ai_context, current_subtopic, ctx_id) =
            if let Some(tab_id) = cust.tab_id {
                let Some(tab) = self.tabs.iter().find(|t| t.read(cx).id == tab_id) else {
                    return div().into_any_element();
                };
                let tr = tab.read(cx);
                (
                    tr.custom_color,
                    tr.startup,
                    tr.pinned,
                    tr.ai_context_id.is_some(),
                    tr.subtopic.clone(),
                    tr.ai_context_id.clone(),
                )
            } else if let Some(ws_id) = cust.workspace_session_id.as_deref() {
                let Some(rec) = cx.global::<AppState>().workspace_sessions.get(ws_id) else {
                    return div().into_any_element();
                };
                (
                    rec.parsed_color(),
                    false,
                    rec.pinned,
                    true,
                    rec.subtopic.clone(),
                    Some(rec.context_id.clone()),
                )
            } else {
                return div().into_any_element();
            };

        let tab_id_opt = cust.tab_id;
        let ws_id_opt = cust.workspace_session_id.clone();
        let existing_subtopics = ctx_id
            .as_deref()
            .map(|cid| {
                cx.global::<AppState>()
                    .workspace_sessions
                    .subtopics_for_context(cid)
            })
            .unwrap_or_default();

        let popover_left = if self.ai_panel.sidebar_open {
            self.ai_panel.sidebar_width + 12.0
        } else {
            16.0
        };

        let bg = self.scheme.titlebar.to_hsla();
        let fg = self.scheme.titlebar_text.to_hsla();
        let muted = fg.opacity(0.6);
        let border = self.scheme.titlebar_text.to_rgba(0.18);
        let accent = self.scheme.remote.to_hsla();
        let ws_clear = ws_id_opt.clone();
        let ws_pin = ws_id_opt.clone();

        div()
            .id("customize-popover")
            .debug_selector(|| "customize-popover".into())
            .absolute()
            .top(px(54.0))
            .left(px(popover_left))
            .w(px(300.0))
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
            .child(cust.name_input.clone())
            .when(is_ai_context, |d| {
                let sub_input = cust.subtopic_input.clone();
                let tid_chip = tab_id_opt;
                let sid_chip = ws_id_opt.clone();
                let sub_clear_input = cust.subtopic_input.clone();
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(10.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(muted)
                                .child("Subtopic / Theme"),
                        )
                        .child(cust.subtopic_input.clone())
                        .when(
                            !existing_subtopics.is_empty() || current_subtopic.is_some(),
                            |d| {
                                d.child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_1()
                                        .children(
                                            existing_subtopics.into_iter().take(6).enumerate().map(
                                                |(i, topic)| {
                                                    let is_cur = current_subtopic.as_deref()
                                                        == Some(topic.as_str());
                                                    let t_val = topic.clone();
                                                    let s_inp = sub_input.clone();
                                                    let sid_c = sid_chip.clone();
                                                    div()
                                                        .id(("cust-subtopic-chip", i))
                                                        .px_1p5()
                                                        .py_0p5()
                                                        .rounded_sm()
                                                        .cursor_pointer()
                                                        .bg(if is_cur {
                                                            accent.opacity(0.28)
                                                        } else {
                                                            fg.opacity(0.10)
                                                        })
                                                        .hover(|s| s.bg(fg.opacity(0.18)))
                                                        .text_size(px(10.0))
                                                        .text_color(fg)
                                                        .child(topic)
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                let t = t_val.clone();
                                                                s_inp.update(cx, |inp, cx| {
                                                                    inp.set_text(t.clone(), cx)
                                                                });
                                                                this.set_session_subtopic(
                                                                    tid_chip,
                                                                    sid_c.clone(),
                                                                    Some(t),
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                },
                                            ),
                                        )
                                        .when(current_subtopic.is_some(), |d| {
                                            let sid_clr = ws_id_opt.clone();
                                            d.child(
                                                div()
                                                    .id("cust-subtopic-clear")
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded_sm()
                                                    .cursor_pointer()
                                                    .bg(fg.opacity(0.08))
                                                    .hover(|s| s.bg(fg.opacity(0.18)))
                                                    .text_size(px(10.0))
                                                    .text_color(muted)
                                                    .child("× Clear")
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            sub_clear_input
                                                                .update(cx, |inp, cx| {
                                                                    inp.set_text("", cx)
                                                                });
                                                            this.set_session_subtopic(
                                                                tab_id_opt,
                                                                sid_clr.clone(),
                                                                None,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                        }),
                                )
                            },
                        ),
                )
            })
            .when(!is_ai_context, |d| d.child(cust.command_input.clone()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        div()
                            .id("cust-color-none")
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(fg.opacity(0.10))
                            .border_2()
                            .border_color(if active_color.is_none() {
                                fg
                            } else {
                                gpui::transparent_black()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(svg().path("icons/close.svg").size(px(11.0)).text_color(fg))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(tid) = tab_id_opt
                                    && let Some(t) =
                                        this.tabs.iter().find(|t| t.read(cx).id == tid).cloned()
                                {
                                    t.update(cx, |t, _| t.custom_color = None);
                                    this.save_tab_customization(tid, cx);
                                } else if let Some(sid) = ws_clear.as_deref() {
                                    cx.global_mut::<AppState>()
                                        .workspace_sessions
                                        .set_color(sid, None);
                                    notify_all_windows_workspace_sessions(cx);
                                }
                                cx.notify();
                            })),
                    )
                    .children(CustomColor::ALL.iter().enumerate().map(|(i, color)| {
                        let color = *color;
                        let (swatch, _) = self.scheme.custom_color(color);
                        let selected = active_color == Some(color);
                        let ws_pick = ws_id_opt.clone();
                        div()
                            .id(("cust-swatch", i))
                            .debug_selector(move || format!("cust-swatch-{}", color.as_str()))
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(swatch.to_hsla())
                            .border_2()
                            .border_color(if selected {
                                fg
                            } else {
                                gpui::transparent_black()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(tid) = tab_id_opt
                                    && let Some(t) =
                                        this.tabs.iter().find(|t| t.read(cx).id == tid).cloned()
                                {
                                    t.update(cx, |t, _| t.custom_color = Some(color));
                                    this.save_tab_customization(tid, cx);
                                } else if let Some(sid) = ws_pick.as_deref() {
                                    cx.global_mut::<AppState>()
                                        .workspace_sessions
                                        .set_color(sid, Some(color));
                                    notify_all_windows_workspace_sessions(cx);
                                }
                                cx.notify();
                            }))
                    })),
            )
            .child(div().h(px(1.0)).bg(border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().text_xs().text_color(fg).child("Pin Session"))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child("Keep at the top of the sidebar"),
                            ),
                    )
                    .child(
                        div()
                            .id("cust-pin-toggle")
                            .debug_selector(|| "cust-pin-toggle".into())
                            .w(px(38.0))
                            .h(px(20.0))
                            .p(px(2.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(if pinned { accent } else { fg.opacity(0.20) })
                            .flex()
                            .items_center()
                            .when(pinned, |d| d.justify_end())
                            .child(
                                div()
                                    .w(px(16.0))
                                    .h(px(16.0))
                                    .rounded_full()
                                    .bg(gpui::white()),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(tid) = tab_id_opt {
                                    this.toggle_pin_tab(tid, cx);
                                } else if let Some(sid) = ws_pin.as_deref() {
                                    cx.global_mut::<AppState>()
                                        .workspace_sessions
                                        .toggle_pin(sid);
                                    notify_all_windows_workspace_sessions(cx);
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .when(is_ai_context, |d| {
                d.child(div().h(px(1.0)).bg(border)).child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("AI Context session — persisted in Workspace history."),
                )
            })
            .when(!is_ai_context, |d| {
                let tid_startup = tab_id_opt.unwrap_or(0);
                d.child(div().h(px(1.0)).bg(border)).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().text_xs().text_color(fg).child(tr("Startup Tab")))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(tr("Opens when the terminal launches")),
                                ),
                        )
                        .child(
                            div()
                                .id("cust-startup-switch")
                                .w(px(38.0))
                                .h(px(20.0))
                                .p(px(2.0))
                                .rounded_full()
                                .cursor_pointer()
                                .bg(if startup { accent } else { fg.opacity(0.20) })
                                .flex()
                                .items_center()
                                .when(startup, |d| d.justify_end())
                                .child(
                                    div()
                                        .w(px(16.0))
                                        .h(px(16.0))
                                        .rounded_full()
                                        .bg(gpui::white()),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(t) = this
                                        .tabs
                                        .iter()
                                        .find(|t| t.read(cx).id == tid_startup)
                                        .cloned()
                                    {
                                        t.update(cx, |t, _| t.startup = !startup);
                                        this.save_tab_customization(tid_startup, cx);
                                        cx.notify();
                                    }
                                })),
                        ),
                )
            })
            .into_any_element()
    }

    fn render_active_terminal_canvas(
        &self,
        tab: Entity<TermTab>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab_id = tab.read(cx).id;
        let content = if let Some(split) = self.tab_splits.get(&tab_id) {
            self.render_split_node(
                tab_id,
                &split.root,
                split.focused_pane_id,
                Vec::new(),
                window,
                cx,
            )
        } else {
            div().size_full().child(tab).into_any_element()
        };

        let drop_zone = if cx.has_active_drag() {
            self.canvas_drop_zone
        } else {
            None
        };
        let visible_count = self.visible_tab_indices(cx).len();
        let accent = self.scheme.remote.to_hsla();
        let pill_bg = self.scheme.titlebar.to_hsla();
        let pill_fg = self.scheme.titlebar_text.to_hsla();

        div()
            .id("terminal-canvas-drop")
            .relative()
            .size_full()
            .on_drag_move::<DraggedTab>(cx.listener(
                |this, ev: &gpui::DragMoveEvent<DraggedTab>, _, cx| {
                    let b = ev.bounds;
                    let w = f32::from(b.size.width).max(1.0);
                    let h = f32::from(b.size.height).max(1.0);
                    let x = f32::from(ev.event.position.x);
                    let y = f32::from(ev.event.position.y);
                    let left = f32::from(b.origin.x);
                    let top = f32::from(b.origin.y);
                    let inside = x >= left && x <= left + w && y >= top && y <= top + h;
                    let next = if inside {
                        let rx = (x - left) / w;
                        let ry = (y - top) / h;
                        let candidates = [
                            (rx, PaneDirection::Left),
                            (1.0 - rx, PaneDirection::Right),
                            (ry, PaneDirection::Up),
                            (1.0 - ry, PaneDirection::Down),
                        ];
                        candidates
                            .into_iter()
                            .min_by(|a, b| {
                                a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal)
                            })
                            .map(|(_, d)| d)
                    } else {
                        None
                    };
                    if next != this.canvas_drop_zone {
                        this.canvas_drop_zone = next;
                        cx.notify();
                    }
                },
            ))
            .on_drop(cx.listener(|this, dragged: &DraggedTab, window, cx| {
                let zone = this.canvas_drop_zone.take().unwrap_or(PaneDirection::Right);
                this.drop_tab_onto_canvas(dragged.index, zone, window, cx);
            }))
            .child(content)
            .when_some(drop_zone, |d, zone| {
                let (dir_label, is_left, is_right, is_top, is_bottom) = match zone {
                    PaneDirection::Left => ("⬒ Soltar à Esquerda", true, false, false, false),
                    PaneDirection::Right => ("⬒ Soltar à Direita", false, true, false, false),
                    PaneDirection::Up => ("⬓ Soltar Acima", false, false, true, false),
                    PaneDirection::Down => ("⬓ Soltar Abaixo", false, false, false, true),
                };
                let hint = if visible_count <= 1 {
                    format!("{dir_label} (+ Novo Terminal)")
                } else {
                    format!("{dir_label} (Dividir Abas)")
                };
                let preview = div()
                    .absolute()
                    .when(is_left, |p| {
                        p.top_0().bottom_0().left_0().w(gpui::relative(0.5))
                    })
                    .when(is_right, |p| {
                        p.top_0().bottom_0().right_0().w(gpui::relative(0.5))
                    })
                    .when(is_top, |p| {
                        p.left_0().right_0().top_0().h(gpui::relative(0.5))
                    })
                    .when(is_bottom, |p| {
                        p.left_0().right_0().bottom_0().h(gpui::relative(0.5))
                    })
                    .bg(accent.opacity(0.18))
                    .border_2()
                    .border_color(accent.opacity(0.85))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .px_3()
                            .py_1p5()
                            .rounded_md()
                            .bg(pill_bg)
                            .border_1()
                            .border_color(accent)
                            .shadow_md()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pill_fg)
                            .child(hint),
                    );
                d.child(preview)
            })
            .into_any_element()
    }

    fn render_split_node(
        &self,
        tab_id: u64,
        node: &SplitNode<Entity<TermTab>>,
        focused_pane_id: u64,
        path: Vec<bool>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match node {
            SplitNode::Leaf(pane) => {
                let pane_id = pane.read(cx).id;
                let pane_for_left = pane.clone();
                let pane_for_right = pane.clone();
                let focused = pane_id == focused_pane_id;
                let accent_col = self.scheme.remote.to_hsla();
                let border_col = if focused {
                    accent_col.opacity(0.85)
                } else {
                    self.scheme.foreground.to_hsla().opacity(0.14)
                };
                div()
                    .id(("split-pane", pane_id))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .size_full()
                    .border_1()
                    .border_color(border_col)
                    .when(focused, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(px(2.0))
                                .bg(accent_col),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            if let Some(split) = this.tab_splits.get_mut(&tab_id) {
                                split.focused_pane_id = pane_id;
                            }
                            let focus = pane_for_left.read(cx).focus_handle.clone();
                            focus.focus(window, cx);
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, _, window, cx| {
                            if let Some(split) = this.tab_splits.get_mut(&tab_id) {
                                split.focused_pane_id = pane_id;
                            }
                            let focus = pane_for_right.read(cx).focus_handle.clone();
                            focus.focus(window, cx);
                            cx.notify();
                        }),
                    )
                    .child(pane.clone())
                    .into_any_element()
            }
            SplitNode::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let clamped = ratio.clamp(0.15, 0.85);
                let is_vertical = *axis == SplitAxis::Vertical;
                let mut first_path = path.clone();
                first_path.push(false);
                let mut second_path = path.clone();
                second_path.push(true);

                let accent_col = self.scheme.remote.to_hsla();
                let line_col = self.scheme.foreground.to_hsla().opacity(0.14);
                let path_for_drag = path.clone();
                let path_for_extent = path.clone();
                let axis_copy = *axis;
                let vp = window.viewport_size();
                let sidebar_w =
                    if !self.tty_only && self.ai_panel.sidebar_open && f32::from(vp.width) >= 440.0
                    {
                        self.ai_panel
                            .sidebar_width
                            .clamp(200.0, (f32::from(vp.width) - 260.0).max(200.0))
                    } else {
                        0.0
                    };
                let root_extent = if is_vertical {
                    (f32::from(vp.width) - sidebar_w).max(200.0)
                } else {
                    (f32::from(vp.height) - 82.0).max(160.0)
                };
                let divider_id = SharedString::from(format!(
                    "split-div-{tab_id}-{}",
                    path.iter()
                        .map(|b| if *b { '1' } else { '0' })
                        .collect::<String>()
                ));

                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .size_full()
                    .flex()
                    .when(is_vertical, |d| d.flex_row())
                    .when(!is_vertical, |d| d.flex_col())
                    .child(
                        div()
                            .flex_shrink_0()
                            .min_w_0()
                            .min_h_0()
                            .when(is_vertical, |d| d.w(gpui::relative(clamped)).h_full())
                            .when(!is_vertical, |d| d.h(gpui::relative(clamped)).w_full())
                            .flex()
                            .child(self.render_split_node(
                                tab_id,
                                first,
                                focused_pane_id,
                                first_path,
                                window,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .id(divider_id)
                            .flex_shrink_0()
                            .when(is_vertical, |d| {
                                d.w(px(5.0)).h_full().cursor(CursorStyle::ResizeLeftRight)
                            })
                            .when(!is_vertical, |d| {
                                d.h(px(5.0)).w_full().cursor(CursorStyle::ResizeUpDown)
                            })
                            .bg(line_col)
                            .hover(|s| s.bg(accent_col.opacity(0.65)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    if ev.click_count == 2 {
                                        if let Some(split) = this.tab_splits.get_mut(&tab_id)
                                            && split.root.set_ratio_at_path(&path_for_drag, 0.5)
                                        {
                                            cx.notify();
                                        }
                                        return;
                                    }
                                    let frac = this.tab_splits.get(&tab_id).map_or(1.0, |s| {
                                        s.root.extent_fraction_at_path(&path_for_extent, axis_copy)
                                    });
                                    let start_pos = if axis_copy == SplitAxis::Vertical {
                                        f32::from(ev.position.x)
                                    } else {
                                        f32::from(ev.position.y)
                                    };
                                    this.resize_drag = Some(ResizeDrag::SplitRatio {
                                        tab_id,
                                        path: path_for_drag.clone(),
                                        axis: axis_copy,
                                        start_pos,
                                        start_ratio: clamped,
                                        container_extent: (root_extent * frac).max(120.0),
                                    });
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .child(self.render_split_node(
                                tab_id,
                                second,
                                focused_pane_id,
                                second_path,
                                window,
                                cx,
                            )),
                    )
                    .into_any_element()
            }
        }
    }

    fn render_overview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ov_bg = self.scheme.overview_bg.to_hsla();
        let fg = self.scheme.foreground.to_hsla();
        let border = fg.opacity(0.14);
        let wash = self.scheme.active_wash();
        let mono = crate::fonts::terminal_font(crate::config::default_monospace_family());
        let done_col = self.scheme.custom_color(CustomColor::Green).0.to_hsla();
        let working_col = self.scheme.custom_color(CustomColor::Blue).0.to_hsla();
        let waiting_col = self.scheme.custom_color(CustomColor::Yellow).0.to_hsla();
        let error_col = self.scheme.custom_color(CustomColor::Red).0.to_hsla();
        let accent_hsla = self.scheme.remote.to_hsla();

        let mut active_hubs: Vec<(DiscoveredContext, Vec<usize>)> = Vec::new();
        for ctx in &self.ai_panel.catalog.contexts {
            let mut indices: Vec<usize> = self
                .tabs
                .iter()
                .enumerate()
                .filter_map(|(idx, t)| {
                    (t.read(cx).ai_context_id.as_deref() == Some(ctx.id.as_str())).then_some(idx)
                })
                .collect();
            if !indices.is_empty() {
                indices.sort_by_key(|&idx| (!self.tabs[idx].read(cx).pinned, idx));
                active_hubs.push((ctx.clone(), indices));
            }
        }
        let known_ids: HashSet<String> = self
            .ai_panel
            .catalog
            .contexts
            .iter()
            .map(|c| c.id.clone())
            .collect();
        let mut general_indices: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(idx, t)| {
                let cid = t.read(cx).ai_context_id.as_deref();
                (cid.is_none_or(|id| !known_ids.contains(id))).then_some(idx)
            })
            .collect();
        general_indices.sort_by_key(|&idx| (!self.tabs[idx].read(cx).pinned, idx));

        let render_card = |idx: usize, ctx_id_opt: Option<String>, cx: &mut Context<Self>| {
            let entity = &self.tabs[idx];
            let tab = entity.read(cx);
            let tab_id = tab.id;
            let active = idx == self.active_index;
            let activity = self.tab_aggregated_activity(entity, cx);
            let pane_count = self.pane_count_for_tab(tab_id);
            let pinned = tab.pinned;
            let (card_bg, card_fg) = tab
                .accent_color()
                .map(|(b, f)| (b.to_hsla(), f.to_hsla()))
                .unwrap_or((self.scheme.background.to_hsla(), fg));
            let running = tab.is_running_highlighted();
            let preview = self
                .active_focused_pane(cx)
                .filter(|p| {
                    tab_id == self.tabs[idx].read(cx).id
                        && self.pane_count_for_tab(tab_id) > 1
                        && self.tab_splits.get(&tab_id).is_some_and(|s| {
                            s.root
                                .find_by(&|q| q.read(cx).id == p.read(cx).id)
                                .is_some()
                        })
                })
                .map(|p| p.read(cx).preview_lines(8).join("\n"))
                .unwrap_or_else(|| tab.preview_lines(8).join("\n"));

            div()
                .id(("overview-card", tab_id))
                .w(px(270.0))
                .h(px(185.0))
                .rounded_lg()
                .overflow_hidden()
                .relative()
                .cursor_pointer()
                .bg(card_bg)
                .border_2()
                .border_color(if active {
                    accent_hsla
                } else {
                    match activity {
                        AgentActivity::Working => working_col.opacity(0.65),
                        AgentActivity::Waiting => waiting_col.opacity(0.65),
                        AgentActivity::Done => done_col.opacity(0.65),
                        AgentActivity::Error => error_col.opacity(0.75),
                        AgentActivity::Idle => fg.opacity(0.18),
                    }
                })
                .hover(|s| s.border_color(fg.opacity(0.55)))
                .shadow_md()
                .flex()
                .flex_col()
                .when(running, |d| d.child(div().absolute().inset_0().bg(wash)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(cid) = ctx_id_opt.clone() {
                        this.ai_panel.selected_context_id = Some(cid);
                    }
                    this.view_mode = ViewMode::Terminal;
                    this.select_tab(idx, window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_context_menu(
                            ContextMenuTarget::Session { tab_id },
                            ev.position,
                            cx,
                        );
                    }),
                )
                .child(
                    div()
                        .relative()
                        .px_2p5()
                        .py_1p5()
                        .border_b_1()
                        .border_color(card_fg.opacity(0.14))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .when(pinned, |d| {
                                    d.child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(waiting_col)
                                            .child("★"),
                                    )
                                })
                                .when(activity != AgentActivity::Idle, |d| {
                                    let dot = match activity {
                                        AgentActivity::Working => working_col,
                                        AgentActivity::Waiting => waiting_col,
                                        AgentActivity::Done => done_col,
                                        AgentActivity::Error => error_col,
                                        AgentActivity::Idle => fg,
                                    };
                                    d.child(
                                        div()
                                            .w(px(6.0))
                                            .h(px(6.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(dot),
                                    )
                                })
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(card_fg)
                                        .truncate()
                                        .child(tab.title.clone()),
                                )
                                .when_some(activity.label(), |d, label| {
                                    let pill_bg = match activity {
                                        AgentActivity::Working => working_col.opacity(0.28),
                                        AgentActivity::Waiting => waiting_col.opacity(0.28),
                                        AgentActivity::Done => done_col.opacity(0.26),
                                        AgentActivity::Error => error_col.opacity(0.28),
                                        AgentActivity::Idle => card_fg.opacity(0.12),
                                    };
                                    d.child(
                                        div()
                                            .px_1()
                                            .rounded_sm()
                                            .bg(pill_bg)
                                            .text_size(px(9.0))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(card_fg)
                                            .child(label),
                                    )
                                })
                                .when(pane_count > 1, |d| {
                                    d.child(
                                        div()
                                            .px_1()
                                            .rounded_sm()
                                            .bg(card_fg.opacity(0.14))
                                            .text_size(px(9.0))
                                            .text_color(card_fg)
                                            .child(format!("⬒ {pane_count}")),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .when(!self.tty_only, |d| {
                                    d.child(
                                        div()
                                            .id(("ov-detach", tab_id))
                                            .w(px(18.0))
                                            .h(px(18.0))
                                            .rounded_full()
                                            .bg(card_fg.opacity(0.12))
                                            .hover(|s| s.bg(card_fg.opacity(0.26)))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                svg()
                                                    .path("icons/detach.svg")
                                                    .size(px(10.0))
                                                    .text_color(card_fg),
                                            )
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.detach_tab_to_tty_window(idx, window, cx);
                                            })),
                                    )
                                })
                                .child(
                                    div()
                                        .id(("ov-close", tab_id))
                                        .w(px(18.0))
                                        .h(px(18.0))
                                        .rounded_full()
                                        .bg(card_fg.opacity(0.15))
                                        .hover(|s| s.bg(card_fg.opacity(0.30)))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            svg()
                                                .path("icons/close.svg")
                                                .size(px(10.0))
                                                .text_color(card_fg),
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.request_close_tab(idx, window, cx);
                                        })),
                                ),
                        ),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .p_2p5()
                        .overflow_hidden()
                        .font(mono.clone())
                        .text_size(px(10.0))
                        .text_color(card_fg.opacity(0.85))
                        .child(preview),
                )
        };

        div()
            .id("tab-overview")
            .debug_selector(|| "tab-overview".into())
            .flex_1()
            .size_full()
            .bg(ov_bg)
            .overflow_y_scroll()
            .p_5()
            .flex()
            .flex_col()
            .gap_5()
            .children(active_hubs.into_iter().map(|(ctx, indices)| {
                let swatch = self.scheme.custom_color(ctx.color).0.to_hsla();
                let ctx_menu_id = ctx.id.clone();
                let ctx_ai = ctx.clone();
                let ctx_shell = ctx.clone();
                let working_cnt = indices
                    .iter()
                    .filter(|&&i| {
                        self.tab_aggregated_activity(&self.tabs[i], cx) == AgentActivity::Working
                    })
                    .count();
                let waiting_cnt = indices
                    .iter()
                    .filter(|&&i| {
                        self.tab_aggregated_activity(&self.tabs[i], cx) == AgentActivity::Waiting
                    })
                    .count();
                let done_cnt = indices
                    .iter()
                    .filter(|&&i| {
                        self.tab_aggregated_activity(&self.tabs[i], cx) == AgentActivity::Done
                    })
                    .count();
                let error_cnt = indices
                    .iter()
                    .filter(|&&i| {
                        self.tab_aggregated_activity(&self.tabs[i], cx) == AgentActivity::Error
                    })
                    .count();
                let cards: Vec<AnyElement> = indices
                    .iter()
                    .map(|&idx| render_card(idx, Some(ctx.id.clone()), cx).into_any_element())
                    .collect();

                div()
                    .id(SharedString::from(format!("ov-hub-{}", ctx.id)))
                    .debug_selector({
                        let id = ctx.id.clone();
                        move || format!("ov-hub-{id}")
                    })
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .pb_1p5()
                            .border_b_1()
                            .border_color(border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.open_context_menu(
                                        ContextMenuTarget::Hub {
                                            context_id: ctx_menu_id.clone(),
                                        },
                                        ev.position,
                                        cx,
                                    );
                                }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().w(px(4.0)).h(px(18.0)).rounded_full().bg(swatch))
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(fg)
                                            .child(ctx.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .px_1p5()
                                            .rounded_full()
                                            .bg(swatch.opacity(0.22))
                                            .text_size(px(10.0))
                                            .text_color(fg)
                                            .child(format!("{}", indices.len())),
                                    )
                                    .when(working_cnt > 0, |d| {
                                        d.child(
                                            div()
                                                .px_1p5()
                                                .rounded_sm()
                                                .bg(working_col.opacity(0.22))
                                                .text_size(px(10.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("● {working_cnt} working")),
                                        )
                                    })
                                    .when(waiting_cnt > 0, |d| {
                                        d.child(
                                            div()
                                                .px_1p5()
                                                .rounded_sm()
                                                .bg(waiting_col.opacity(0.22))
                                                .text_size(px(10.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("● {waiting_cnt} waiting")),
                                        )
                                    })
                                    .when(done_cnt > 0, |d| {
                                        d.child(
                                            div()
                                                .px_1p5()
                                                .rounded_sm()
                                                .bg(done_col.opacity(0.22))
                                                .text_size(px(10.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("● {done_cnt} done")),
                                        )
                                    })
                                    .when(error_cnt > 0, |d| {
                                        d.child(
                                            div()
                                                .px_1p5()
                                                .rounded_sm()
                                                .bg(error_col.opacity(0.24))
                                                .text_size(px(10.0))
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(fg)
                                                .child(format!("● {error_cnt} error")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "ov-hub-shell-{}",
                                                ctx.id
                                            )))
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(fg.opacity(0.10))
                                            .hover(|s| s.bg(fg.opacity(0.20)))
                                            .text_xs()
                                            .text_color(fg)
                                            .child(">_")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.view_mode = ViewMode::Terminal;
                                                this.new_clean_tab_in_context(
                                                    Some(&ctx_shell),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("ov-hub-ai-{}", ctx.id)))
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .cursor_pointer()
                                            .bg(accent_hsla.opacity(0.24))
                                            .hover(|s| s.bg(accent_hsla.opacity(0.40)))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(fg)
                                            .child("+")
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                let agent = this.ai_panel.selected_agent;
                                                this.view_mode = ViewMode::Terminal;
                                                this.launch_context_agent(
                                                    &ctx_ai,
                                                    None,
                                                    Some(agent),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    )
                    .child(div().flex().flex_wrap().gap_4().children(cards))
            }))
            .when(!general_indices.is_empty(), |d| {
                let general_count = general_indices.len();
                let cards: Vec<AnyElement> = general_indices
                    .into_iter()
                    .map(|idx| render_card(idx, None, cx).into_any_element())
                    .collect();
                d.child(
                    div()
                        .id("ov-hub-general")
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(
                            div()
                                .pb_1p5()
                                .border_b_1()
                                .border_color(border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .w(px(4.0))
                                                .h(px(18.0))
                                                .rounded_full()
                                                .bg(fg.opacity(0.35)),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(fg)
                                                .child("General"),
                                        )
                                        .child(
                                            div()
                                                .px_1p5()
                                                .rounded_full()
                                                .bg(fg.opacity(0.12))
                                                .text_size(px(10.0))
                                                .text_color(fg)
                                                .child(format!("{general_count}")),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("ov-hub-shell-general")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .bg(fg.opacity(0.10))
                                        .hover(|s| s.bg(fg.opacity(0.20)))
                                        .text_xs()
                                        .text_color(fg)
                                        .child(">_")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.view_mode = ViewMode::Terminal;
                                            this.ai_panel.selected_context_id = None;
                                            this.new_tab(None, None, None, false, window, cx);
                                        })),
                                ),
                        )
                        .child(div().flex().flex_wrap().gap_4().children(cards)),
                )
            })
    }

    fn render_custom_tabs_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ov_bg = self.scheme.overview_bg.to_hsla();
        let card_bg = self.scheme.background.to_hsla();
        let fg = self.scheme.foreground.to_hsla();
        let muted = fg.opacity(0.6);
        let border = fg.opacity(0.14);
        let accent = self.scheme.remote.to_hsla();

        let (entries, open_ids): (Vec<CustomTabEntry>, HashSet<u64>) = {
            let state = cx.global::<AppState>();
            let entries = state.custom_tabs.entries.clone();
            let open_ids = entries
                .iter()
                .filter(|e| state.is_entry_open(e.id, cx))
                .map(|e| e.id)
                .collect();
            (entries, open_ids)
        };

        let closed_ids: Vec<u64> = entries
            .iter()
            .filter(|e| !open_ids.contains(&e.id))
            .map(|e| e.id)
            .collect();
        let chosen_count = closed_ids
            .iter()
            .filter(|id| self.selected_custom_ids.contains(id))
            .count();
        let all_selected = !closed_ids.is_empty() && chosen_count == closed_ids.len();

        div()
            .id("custom-tabs-page")
            .flex_1()
            .size_full()
            .relative()
            .bg(ov_bg)
            .flex()
            .flex_col()
            .child(
                div()
                    .id("custom-tabs-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .p_6()
                    .pb(px(84.0))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(660.0))
                            .rounded_lg()
                            .bg(card_bg)
                            .border_1()
                            .border_color(border)
                            .overflow_hidden()
                            .children(entries.iter().enumerate().map(|(idx, entry)| {
                                let eid = entry.id;
                                let is_open = open_ids.contains(&eid);
                                let checked = is_open || self.selected_custom_ids.contains(&eid);
                                let color_bar = entry
                                    .custom_color()
                                    .map(|c| self.scheme.custom_color(c).0.to_hsla());
                                let folder = format_with_tilde(std::path::Path::new(&entry.cwd));
                                let subtitle = match &entry.run {
                                    Some(r) => format!("{folder}\n{r}"),
                                    None => folder,
                                };
                                let drag_info = DraggedCustomEntry { id: eid };
                                let startup = entry.startup;

                                div()
                                    .id(("custom-row", eid))
                                    .px_3()
                                    .py_2p5()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .when(idx > 0, |d| d.border_t_1().border_color(border))
                                    .on_drag(drag_info, move |_, pos, _, cx| {
                                        cx.new(|_| DragCustomPreview { pos })
                                    })
                                    .on_drop(cx.listener(
                                        move |this, dragged: &DraggedCustomEntry, _, cx| {
                                            cx.global_mut::<AppState>()
                                                .custom_tabs
                                                .move_entry(dragged.id, idx);
                                            notify_all_windows_custom_tabs(cx);
                                            let _ = this;
                                        },
                                    ))
                                    .child(
                                        div().text_xs().text_color(muted).cursor_move().child("⋮⋮"),
                                    )
                                    .child(
                                        div()
                                            .w(px(4.0))
                                            .h(px(30.0))
                                            .rounded_sm()
                                            .bg(color_bar.unwrap_or(gpui::transparent_black())),
                                    )
                                    .child(
                                        div()
                                            .id(("custom-check", eid))
                                            .w(px(18.0))
                                            .h(px(18.0))
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(if checked { accent } else { border })
                                            .bg(if checked {
                                                accent.opacity(if is_open { 0.45 } else { 1.0 })
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .when(!is_open, |d| d.cursor_pointer())
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(self.scheme.remote_text.to_hsla())
                                            .when(checked, |d| d.child("✓"))
                                            .when(!is_open, |d| {
                                                d.on_click(cx.listener(move |this, _, _, cx| {
                                                    if !this.selected_custom_ids.remove(&eid) {
                                                        this.selected_custom_ids.insert(eid);
                                                    }
                                                    cx.notify();
                                                }))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(fg)
                                                    .truncate()
                                                    .child(entry.display_title()),
                                            )
                                            .child(
                                                div().text_xs().text_color(muted).child(subtitle),
                                            ),
                                    )
                                    .child(
                                        div().text_xs().text_color(muted).child(tr("Startup Tab")),
                                    )
                                    .child(
                                        div()
                                            .id(("custom-startup", eid))
                                            .w(px(36.0))
                                            .h(px(20.0))
                                            .p(px(2.0))
                                            .rounded_full()
                                            .cursor_pointer()
                                            .bg(if startup { accent } else { fg.opacity(0.20) })
                                            .flex()
                                            .items_center()
                                            .when(startup, |d| d.justify_end())
                                            .child(
                                                div()
                                                    .w(px(16.0))
                                                    .h(px(16.0))
                                                    .rounded_full()
                                                    .bg(gpui::white()),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if let Some(tab) = this
                                                    .tabs
                                                    .iter()
                                                    .find(|t| {
                                                        t.read(cx).custom_entry_id == Some(eid)
                                                    })
                                                    .cloned()
                                                {
                                                    tab.update(cx, |t, _| t.startup = !startup);
                                                    let id = tab.read(cx).id;
                                                    this.save_tab_customization(id, cx);
                                                } else {
                                                    cx.global_mut::<AppState>()
                                                        .custom_tabs
                                                        .set_startup(eid, !startup);
                                                    notify_all_windows_custom_tabs(cx);
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(("custom-remove", eid))
                                            .w(px(24.0))
                                            .h(px(24.0))
                                            .rounded_full()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(fg.opacity(0.12)))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                svg()
                                                    .path("icons/close.svg")
                                                    .size(px(11.0))
                                                    .text_color(muted),
                                            )
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.remove_custom_entry(eid, window, cx);
                                            })),
                                    )
                            })),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(20.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .gap_3()
                    .child(
                        div()
                            .id("custom-select-all")
                            .px_4()
                            .py_2()
                            .rounded_full()
                            .bg(card_bg)
                            .border_1()
                            .border_color(border)
                            .when(!closed_ids.is_empty(), |d| {
                                d.cursor_pointer().hover(|s| s.bg(fg.opacity(0.08)))
                            })
                            .text_sm()
                            .text_color(if closed_ids.is_empty() { muted } else { fg })
                            .child(if all_selected {
                                tr("Select None")
                            } else {
                                tr("Select All")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if closed_ids.is_empty() {
                                    return;
                                }
                                if all_selected {
                                    this.selected_custom_ids.clear();
                                } else {
                                    this.selected_custom_ids.extend(closed_ids.iter().copied());
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .id("custom-open-selected")
                            .px_5()
                            .py_2()
                            .rounded_full()
                            .bg(if chosen_count > 0 {
                                accent
                            } else {
                                accent.opacity(0.35)
                            })
                            .when(chosen_count > 0, |d| d.cursor_pointer())
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(self.scheme.remote_text.to_hsla())
                            .child(tr("Open"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if chosen_count > 0 {
                                    this.open_selected_custom_tabs(window, cx);
                                }
                            })),
                    ),
            )
    }

    fn render_close_confirm(
        &self,
        confirm: &CloseConfirm,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let bg = self.scheme.titlebar.to_hsla();
        let fg = self.scheme.titlebar_text.to_hsla();
        let muted = fg.opacity(0.65);
        let border = fg.opacity(0.16);
        let danger = self.scheme.admin.to_hsla();

        let (heading, busy_indices): (&'static str, Vec<usize>) = match confirm {
            CloseConfirm::Tab(idx) => (tr("Close Tab?"), vec![*idx]),
            CloseConfirm::Window => (
                tr("Close Window?"),
                self.tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.read(cx).session_state.kind != SessionKind::Idle)
                    .map(|(i, _)| i)
                    .collect(),
            ),
        };

        div()
            .id("close-confirm-backdrop")
            .absolute()
            .inset_0()
            .bg(gpui::black().opacity(0.45))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(380.0))
                    .p_5()
                    .rounded_xl()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(fg)
                            .child(heading),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(tr("Some processes are still running.")),
                    )
                    .child(
                        div()
                            .rounded_md()
                            .bg(self.scheme.background.to_hsla())
                            .border_1()
                            .border_color(border)
                            .overflow_hidden()
                            .children(busy_indices.iter().enumerate().filter_map(|(pos, &idx)| {
                                let tab = self.tabs.get(idx)?.read(cx);
                                let label = if !tab.session_state.command_line.is_empty() {
                                    tab.session_state.command_line.clone()
                                } else {
                                    tab.title.clone()
                                };
                                let bar_col = tab
                                    .accent_color()
                                    .map(|(c, _)| c.to_hsla())
                                    .unwrap_or(self.scheme.remote.to_hsla());
                                Some(
                                    div()
                                        .px_3()
                                        .py_2()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .when(pos > 0, |d| d.border_t_1().border_color(border))
                                        .child(div().w(px(3.0)).h(px(16.0)).bg(bar_col))
                                        .child(
                                            div().text_xs().text_color(fg).truncate().child(label),
                                        ),
                                )
                            })),
                    )
                    .child(
                        div()
                            .mt_2()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                div()
                                    .id("confirm-cancel")
                                    .px_4()
                                    .py_1p5()
                                    .rounded_md()
                                    .bg(fg.opacity(0.10))
                                    .hover(|s| s.bg(fg.opacity(0.18)))
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(fg)
                                    .child(tr("_Cancel"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.close_confirm = None;
                                        this.focus_active_terminal(window, cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("confirm-close")
                                    .px_4()
                                    .py_1p5()
                                    .rounded_md()
                                    .bg(danger)
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(gpui::white())
                                    .child(tr("_Close"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let action = this.close_confirm.take();
                                        match action {
                                            Some(CloseConfirm::Tab(idx)) => {
                                                this.finalize_close_tab(idx, window, cx);
                                            }
                                            Some(CloseConfirm::Window) => {
                                                this.force_close = true;
                                                this.record_all_tabs(cx);
                                                for tab in &this.tabs {
                                                    tab.update(cx, |t, _| {
                                                        t.closing = true;
                                                        t.backend.hangup();
                                                    });
                                                }
                                                window.remove_window();
                                            }
                                            None => {}
                                        }
                                    })),
                            ),
                    ),
            )
    }

    fn render_window_context_menu(
        &self,
        menu: &WindowContextMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bg = self.scheme.titlebar.to_hsla();
        let fg = self.scheme.titlebar_text.to_hsla();
        let muted = fg.opacity(0.55);
        let border = self.scheme.titlebar_text.to_rgba(0.18);
        let hover_bg = self.scheme.titlebar_text.to_rgba(0.11);
        let danger = self.scheme.custom_color(CustomColor::Red).0.to_hsla();

        let vp = window.viewport_size();
        let menu_w = 232.0f32;
        let est_h = match &menu.target {
            ContextMenuTarget::Hub { .. } => 360.0f32,
            ContextMenuTarget::Session { .. } => 420.0f32,
            ContextMenuTarget::SavedSession { .. } => 340.0f32,
            ContextMenuTarget::Skill { .. } => 240.0f32,
        };
        let max_x = (f32::from(vp.width) - menu_w - 8.0).max(8.0);
        let max_y = (f32::from(vp.height) - est_h - 8.0).max(8.0);
        let pos = gpui::point(
            px(f32::from(menu.position.x).clamp(8.0, max_x)),
            px(f32::from(menu.position.y).clamp(8.0, max_y)),
        );

        let body = match &menu.target {
            ContextMenuTarget::Hub { context_id } => {
                self.build_hub_context_menu(context_id, bg, fg, muted, border, hover_bg, danger, cx)
            }
            ContextMenuTarget::Session { tab_id } => self
                .build_session_context_menu(*tab_id, bg, fg, muted, border, hover_bg, danger, cx),
            ContextMenuTarget::SavedSession { session_id } => self
                .build_saved_session_context_menu(
                    session_id, bg, fg, muted, border, hover_bg, danger, cx,
                ),
            ContextMenuTarget::Skill { skill } => {
                self.build_skill_context_menu(skill, bg, fg, muted, border, hover_bg, cx)
            }
        };

        anchored()
            .position(pos)
            .child(
                div()
                    .id("window-context-menu")
                    .w(px(menu_w))
                    .p_1()
                    .rounded_lg()
                    .bg(bg)
                    .border_1()
                    .border_color(border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(body),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn context_menu_row(
        id: SharedString,
        label: impl Into<SharedString>,
        shortcut: Option<&'static str>,
        enabled: bool,
        danger_tone: bool,
        fg: gpui::Hsla,
        muted: gpui::Hsla,
        hover_bg: gpui::Hsla,
        danger: gpui::Hsla,
    ) -> gpui::Stateful<gpui::Div> {
        let label: SharedString = label.into();
        let text_col = if !enabled {
            fg.opacity(0.35)
        } else if danger_tone {
            danger
        } else {
            fg
        };
        div()
            .id(id)
            .px_2p5()
            .py_1()
            .rounded_sm()
            .text_xs()
            .text_color(text_col)
            .when(enabled, |d| {
                d.cursor_pointer().hover(move |s| s.bg(hover_bg))
            })
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().truncate().child(label))
            .when_some(shortcut, |d, sc| {
                d.child(div().text_size(px(10.0)).text_color(muted).child(sc))
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn build_hub_context_menu(
        &self,
        context_id: &str,
        _bg: gpui::Hsla,
        fg: gpui::Hsla,
        muted: gpui::Hsla,
        border: gpui::Hsla,
        hover_bg: gpui::Hsla,
        danger: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ctx_pos) = self
            .ai_panel
            .catalog
            .contexts
            .iter()
            .position(|c| c.id == context_id)
        else {
            return div()
                .text_xs()
                .text_color(muted)
                .p_2()
                .child("Hub not found")
                .into_any_element();
        };
        let ctx = self.ai_panel.catalog.contexts[ctx_pos].clone();
        let total_ctx = self.ai_panel.catalog.contexts.len();
        let can_up = ctx_pos > 0;
        let can_down = ctx_pos + 1 < total_ctx;
        let open_count = self
            .tabs
            .iter()
            .filter(|t| t.read(cx).ai_context_id.as_deref() == Some(context_id))
            .count();
        let selected_agent = self.ai_panel.selected_agent;
        let cfg = &cx.global::<AppState>().ai_context_config;
        let has_custom = cfg.context_colors.contains_key(context_id)
            || cfg.context_order.iter().any(|id| id == context_id);

        let id_agent = ctx.clone();
        let id_shell = ctx.clone();
        let id_top = ctx.id.clone();
        let id_up = ctx.id.clone();
        let id_down = ctx.id.clone();
        let id_reset = ctx.id.clone();
        let id_clear_col = ctx.id.clone();
        let path_reveal = ctx.path.clone();
        let path_copy = ctx.path.to_string_lossy().into_owned();
        let id_close_all = ctx.id.clone();
        let active_ids: HashSet<String> = self
            .tabs
            .iter()
            .filter_map(|t| t.read(cx).workspace_session_id.clone())
            .collect();
        let dormant_count = cx
            .global::<AppState>()
            .workspace_sessions
            .for_context(context_id)
            .into_iter()
            .filter(|s| !active_ids.contains(&s.id))
            .count();
        let id_clear_history = ctx.id.clone();

        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(fg)
                            .truncate()
                            .child(ctx.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(muted)
                            .truncate()
                            .child(format_with_tilde(&ctx.path)),
                    ),
            )
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(CustomColor::ALL.iter().enumerate().map(|(i, color)| {
                        let color = *color;
                        let swatch = self.scheme.custom_color(color).0.to_hsla();
                        let selected = ctx.color == color;
                        let cid = ctx.id.clone();
                        div()
                            .id(("ctx-menu-hub-color", i))
                            .debug_selector(move || {
                                format!("ctx-menu-hub-color-{}", color.as_str())
                            })
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(swatch)
                            .border_2()
                            .border_color(if selected {
                                fg
                            } else {
                                gpui::transparent_black()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                this.set_context_color(&cid, Some(color), cx);
                            }))
                    }))
                    .child(
                        div()
                            .id("ctx-menu-hub-color-reset")
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(fg.opacity(0.10))
                            .hover(|s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(9.5))
                            .text_color(muted)
                            .child("↺")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                this.set_context_color(&id_clear_col, None, cx);
                            })),
                    ),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-hub-agent".into(),
                    format!("+ New {} Session", selected_agent.label()),
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.launch_context_agent(&id_agent, None, Some(selected_agent), window, cx);
                })),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-hub-shell".into(),
                    ">_ New Clean Shell",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.new_clean_tab_in_context(Some(&id_shell), window, cx);
                })),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-hub-top".into(),
                    "⇡ Move to Top",
                    None,
                    can_up,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .when(can_up, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        this.reorder_context(&id_top, ContextOrderOp::ToTop, cx);
                    }))
                }),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-hub-up".into(),
                    "↑ Move Up",
                    None,
                    can_up,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .when(can_up, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        this.reorder_context(&id_up, ContextOrderOp::Up, cx);
                    }))
                }),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-hub-down".into(),
                    "↓ Move Down",
                    None,
                    can_down,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .when(can_down, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        this.reorder_context(&id_down, ContextOrderOp::Down, cx);
                    }))
                }),
            )
            .when(has_custom, |d| {
                d.child(
                    Self::context_menu_row(
                        "ctx-menu-hub-reset".into(),
                        "↺ Reset Color & Order",
                        None,
                        true,
                        false,
                        fg,
                        muted,
                        hover_bg,
                        danger,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        this.reset_context_customization(&id_reset, cx);
                    })),
                )
            })
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-hub-reveal".into(),
                    "Reveal in Finder",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.reveal_path_in_file_manager(&path_reveal);
                    cx.notify();
                })),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-hub-copy".into(),
                    "Copy Folder Path",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.copy_text_to_clipboard(path_copy.clone(), None, cx);
                })),
            )
            .when(open_count > 0 || dormant_count > 0, |d| {
                d.child(div().h(px(1.0)).my_1().bg(border))
                    .when(open_count > 0, |d| {
                        d.child(
                            Self::context_menu_row(
                                "ctx-menu-hub-close-all".into(),
                                format!("⏹ End Active Sessions ({open_count})"),
                                None,
                                true,
                                false,
                                fg,
                                muted,
                                hover_bg,
                                danger,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.context_menu = None;
                                    this.close_all_tabs_in_context(&id_close_all, window, cx);
                                },
                            )),
                        )
                    })
                    .when(dormant_count > 0, |d| {
                        d.child(
                            Self::context_menu_row(
                                "ctx-menu-hub-clear-history".into(),
                                format!("🗑 Clear Saved History ({dormant_count})"),
                                None,
                                true,
                                true,
                                fg,
                                muted,
                                hover_bg,
                                danger,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.context_menu = None;
                                    this.clear_saved_history_for_context(&id_clear_history, cx);
                                },
                            )),
                        )
                    })
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_session_context_menu(
        &self,
        tab_id: u64,
        _bg: gpui::Hsla,
        fg: gpui::Hsla,
        muted: gpui::Hsla,
        border: gpui::Hsla,
        hover_bg: gpui::Hsla,
        danger: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(idx) = self.tabs.iter().position(|t| t.read(cx).id == tab_id) else {
            return div()
                .text_xs()
                .text_color(muted)
                .p_2()
                .child("Session closed")
                .into_any_element();
        };
        let tab = self.tabs[idx].read(cx);
        let title = tab.title.clone();
        let active_color = tab.custom_color;
        let pinned = tab.pinned;
        let cwd = tab.current_directory();
        let cwd_str = cwd.to_string_lossy().into_owned();
        let ctx_id = tab.ai_context_id.clone();
        let current_subtopic = tab.subtopic.clone();
        let hub_subtopics = ctx_id
            .as_deref()
            .map(|cid| {
                cx.global::<AppState>()
                    .workspace_sessions
                    .subtopics_for_context(cid)
            })
            .unwrap_or_default();
        let visible_count = self.visible_tab_indices(cx).len();
        let split_v_sc = if cfg!(target_os = "macos") {
            "⌘D"
        } else {
            "⌃⇧D"
        };
        let split_h_sc = if cfg!(target_os = "macos") {
            "⌘⇧D"
        } else {
            "⌃⇧E"
        };
        let close_sc = if cfg!(target_os = "macos") {
            "⌘W"
        } else {
            "⌃⇧W"
        };
        let detach_sc = if cfg!(target_os = "macos") {
            "⌘⌥N"
        } else {
            "⌃⌥N"
        };

        let cwd_for_dup = cwd_str.clone();
        let cwd_for_reveal = cwd.clone();
        let cwd_for_copy = cwd_str.clone();
        let title_for_dup = title.clone();

        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(fg)
                            .truncate()
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(muted)
                            .truncate()
                            .child(format_with_tilde(&cwd)),
                    ),
            )
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(CustomColor::ALL.iter().enumerate().map(|(i, color)| {
                        let color = *color;
                        let swatch = self.scheme.custom_color(color).0.to_hsla();
                        let selected = active_color == Some(color);
                        div()
                            .id(("ctx-menu-tab-color", i))
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(swatch)
                            .border_2()
                            .border_color(if selected {
                                fg
                            } else {
                                gpui::transparent_black()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                if let Some(t) =
                                    this.tabs.iter().find(|t| t.read(cx).id == tab_id).cloned()
                                {
                                    t.update(cx, |t, _| t.custom_color = Some(color));
                                    this.save_tab_customization(tab_id, cx);
                                    cx.notify();
                                }
                            }))
                    }))
                    .child(
                        div()
                            .id("ctx-menu-tab-color-clear")
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(fg.opacity(0.10))
                            .hover(|s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.0))
                            .text_color(muted)
                            .child("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                if let Some(t) =
                                    this.tabs.iter().find(|t| t.read(cx).id == tab_id).cloned()
                                {
                                    t.update(cx, |t, _| t.custom_color = None);
                                    this.save_tab_customization(tab_id, cx);
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-tab-rename".into(),
                    if ctx_id.is_some() {
                        "Rename / Subtopic…"
                    } else {
                        "Rename / Customize…"
                    },
                    Some("F2"),
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.open_customize_for_tab(tab_id, window, cx);
                })),
            )
            .when(
                ctx_id.is_some() && (!hub_subtopics.is_empty() || current_subtopic.is_some()),
                |d| {
                    d.children(
                        hub_subtopics
                            .into_iter()
                            .take(5)
                            .enumerate()
                            .map(|(i, topic)| {
                                let is_cur = current_subtopic.as_deref() == Some(topic.as_str());
                                let label = if is_cur {
                                    format!("✓ Subtopic: {topic}")
                                } else {
                                    format!("📁 Move to {topic}")
                                };
                                Self::context_menu_row(
                                    SharedString::from(format!("ctx-menu-tab-sub-{i}")),
                                    label,
                                    None,
                                    !is_cur,
                                    false,
                                    fg,
                                    muted,
                                    hover_bg,
                                    danger,
                                )
                                .when(!is_cur, |r| {
                                    let t = topic.clone();
                                    r.on_click(cx.listener(move |this, _, _, cx| {
                                        this.context_menu = None;
                                        this.set_session_subtopic(
                                            Some(tab_id),
                                            None,
                                            Some(t.clone()),
                                            cx,
                                        );
                                    }))
                                })
                            }),
                    )
                    .when(current_subtopic.is_some(), |d| {
                        d.child(
                            Self::context_menu_row(
                                "ctx-menu-tab-sub-clear".into(),
                                "× Clear Subtopic",
                                None,
                                true,
                                false,
                                fg,
                                muted,
                                hover_bg,
                                danger,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.context_menu = None;
                                    this.set_session_subtopic(Some(tab_id), None, None, cx);
                                },
                            )),
                        )
                    })
                },
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-tab-pin".into(),
                    if pinned {
                        "☆ Unpin Session"
                    } else {
                        "★ Pin Session"
                    },
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.toggle_pin_tab(tab_id, cx);
                })),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-tab-split-v".into(),
                    "⬒ Split Vertical",
                    Some(split_v_sc),
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    if let Some(i) = this.tabs.iter().position(|t| t.read(cx).id == tab_id) {
                        this.select_tab(i, window, cx);
                        this.split_active_pane(SplitAxis::Vertical, window, cx);
                    }
                })),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-tab-split-h".into(),
                    "⬓ Split Horizontal",
                    Some(split_h_sc),
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    if let Some(i) = this.tabs.iter().position(|t| t.read(cx).id == tab_id) {
                        this.select_tab(i, window, cx);
                        this.split_active_pane(SplitAxis::Horizontal, window, cx);
                    }
                })),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-tab-dup".into(),
                    "Duplicate Shell Here",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click({
                    let ctx_id_dup = ctx_id.clone();
                    cx.listener(move |this, _, window, cx| {
                        this.context_menu = None;
                        if let Some(cid) = ctx_id_dup.clone() {
                            this.open_ai_context_tab_in_window(
                                cid,
                                title_for_dup.clone(),
                                active_color,
                                &cwd_for_dup,
                                None,
                                true,
                                None,
                                window,
                                cx,
                            );
                        } else {
                            this.new_tab(None, Some(&cwd_for_dup), None, false, window, cx);
                        }
                    })
                }),
            )
            .when(!self.tty_only, |d| {
                d.child(
                    Self::context_menu_row(
                        "ctx-menu-tab-detach".into(),
                        "↗ Detach to TTY Window",
                        Some(detach_sc),
                        true,
                        false,
                        fg,
                        muted,
                        hover_bg,
                        danger,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.context_menu = None;
                        if let Some(i) = this.tabs.iter().position(|t| t.read(cx).id == tab_id) {
                            this.detach_tab_to_tty_window(i, window, cx);
                        }
                    })),
                )
            })
            .when(self.tty_only, |d| {
                let reattach_sc = if cfg!(target_os = "macos") {
                    "⌘⌥R"
                } else {
                    "⌃⌥R"
                };
                d.child(
                    Self::context_menu_row(
                        "ctx-menu-tab-reattach".into(),
                        "↙ Reattach to Main Window",
                        Some(reattach_sc),
                        true,
                        false,
                        fg,
                        muted,
                        hover_bg,
                        danger,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.context_menu = None;
                        if let Some(i) = this.tabs.iter().position(|t| t.read(cx).id == tab_id) {
                            this.reattach_tab_to_main(i, window, cx);
                        }
                    })),
                )
            })
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-tab-reveal".into(),
                    "Reveal Folder in Finder",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.reveal_path_in_file_manager(&cwd_for_reveal);
                    cx.notify();
                })),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-tab-copy-cwd".into(),
                    "Copy Folder Path",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.copy_text_to_clipboard(cwd_for_copy.clone(), None, cx);
                })),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-tab-close".into(),
                    if ctx_id.is_some() {
                        "⏹ End Session (Keep in History)"
                    } else {
                        "Close Tab"
                    },
                    Some(close_sc),
                    true,
                    ctx_id.is_none(),
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    if let Some(i) = this.tabs.iter().position(|t| t.read(cx).id == tab_id) {
                        this.request_close_tab(i, window, cx);
                    }
                })),
            )
            .when(ctx_id.is_some(), |d| {
                d.child(
                    Self::context_menu_row(
                        "ctx-menu-tab-delete-perm".into(),
                        "🗑 Delete Session Permanently",
                        None,
                        true,
                        true,
                        fg,
                        muted,
                        hover_bg,
                        danger,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.context_menu = None;
                        this.delete_live_session_by_tab_id(tab_id, window, cx);
                    })),
                )
            })
            .when(visible_count > 1, |d| {
                d.child(
                    Self::context_menu_row(
                        "ctx-menu-tab-close-others".into(),
                        "Close Other Tabs",
                        None,
                        true,
                        true,
                        fg,
                        muted,
                        hover_bg,
                        danger,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.context_menu = None;
                        let others: Vec<usize> = this
                            .visible_tab_indices(cx)
                            .into_iter()
                            .filter(|&i| this.tabs[i].read(cx).id != tab_id)
                            .collect();
                        for i in others.into_iter().rev() {
                            this.request_close_tab(i, window, cx);
                        }
                    })),
                )
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_saved_session_context_menu(
        &self,
        session_id: &str,
        _bg: gpui::Hsla,
        fg: gpui::Hsla,
        muted: gpui::Hsla,
        border: gpui::Hsla,
        hover_bg: gpui::Hsla,
        danger: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(rec) = cx
            .global::<AppState>()
            .workspace_sessions
            .get(session_id)
            .cloned()
        else {
            return div()
                .text_xs()
                .text_color(muted)
                .p_2()
                .child("Session removed")
                .into_any_element();
        };
        let active_color = rec.parsed_color();
        let hub_subtopics = cx
            .global::<AppState>()
            .workspace_sessions
            .subtopics_for_context(&rec.context_id);
        let sid_resume = rec.id.clone();
        let sid_fork = rec.id.clone();
        let sid_edit = rec.id.clone();
        let sid_pin = rec.id.clone();
        let sid_del = rec.id.clone();
        let sid_clear_col = rec.id.clone();
        let sid_clear_sub = rec.id.clone();
        let cwd_reveal = Path::new(&rec.cwd).to_path_buf();
        let subtitle = match (rec.agent_profile, rec.subtopic.as_deref()) {
            (Some(a), Some(sub)) => format!(
                "{} · {} · {}",
                a.label(),
                sub,
                format_with_tilde(&cwd_reveal)
            ),
            (Some(a), None) => format!("{} · {}", a.label(), format_with_tilde(&cwd_reveal)),
            (None, Some(sub)) => format!("{sub} · {}", format_with_tilde(&cwd_reveal)),
            (None, None) => format_with_tilde(&cwd_reveal),
        };

        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(fg)
                            .truncate()
                            .child(rec.display_title().to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(muted)
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(CustomColor::ALL.iter().enumerate().map(|(i, color)| {
                        let color = *color;
                        let swatch = self.scheme.custom_color(color).0.to_hsla();
                        let selected = active_color == Some(color);
                        let sid = rec.id.clone();
                        div()
                            .id(("ctx-menu-saved-color", i))
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(swatch)
                            .border_2()
                            .border_color(if selected {
                                fg
                            } else {
                                gpui::transparent_black()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                cx.global_mut::<AppState>()
                                    .workspace_sessions
                                    .set_color(&sid, Some(color));
                                notify_all_windows_workspace_sessions(cx);
                                cx.notify();
                            }))
                    }))
                    .child(
                        div()
                            .id("ctx-menu-saved-color-clear")
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded_full()
                            .cursor_pointer()
                            .bg(fg.opacity(0.10))
                            .hover(|s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(10.0))
                            .text_color(muted)
                            .child("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                cx.global_mut::<AppState>()
                                    .workspace_sessions
                                    .set_color(&sid_clear_col, None);
                                notify_all_windows_workspace_sessions(cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-saved-resume".into(),
                    "▶ Resume Conversation",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.resume_workspace_session(sid_resume.clone(), false, window, cx);
                })),
            )
            .when(rec.agent_profile.is_some(), |d| {
                d.child(
                    Self::context_menu_row(
                        "ctx-menu-saved-fork".into(),
                        "⚡ Branch / Fork Copy",
                        None,
                        true,
                        false,
                        fg,
                        muted,
                        hover_bg,
                        danger,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.context_menu = None;
                        this.resume_workspace_session(sid_fork.clone(), true, window, cx);
                    })),
                )
            })
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-saved-edit".into(),
                    "Rename / Subtopic…",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.open_customize_for_saved_session(sid_edit.clone(), window, cx);
                })),
            )
            .children(
                hub_subtopics
                    .into_iter()
                    .take(5)
                    .enumerate()
                    .map(|(i, topic)| {
                        let is_cur = rec.subtopic.as_deref() == Some(topic.as_str());
                        let sid_m = rec.id.clone();
                        Self::context_menu_row(
                            SharedString::from(format!("ctx-menu-saved-sub-{i}")),
                            if is_cur {
                                format!("✓ Subtopic: {topic}")
                            } else {
                                format!("📁 Move to {topic}")
                            },
                            None,
                            !is_cur,
                            false,
                            fg,
                            muted,
                            hover_bg,
                            danger,
                        )
                        .when(!is_cur, |r| {
                            let t = topic.clone();
                            r.on_click(cx.listener(move |this, _, _, cx| {
                                this.context_menu = None;
                                this.set_session_subtopic(
                                    None,
                                    Some(sid_m.clone()),
                                    Some(t.clone()),
                                    cx,
                                );
                            }))
                        })
                    }),
            )
            .when(rec.subtopic.is_some(), |d| {
                d.child(
                    Self::context_menu_row(
                        "ctx-menu-saved-sub-clear".into(),
                        "× Clear Subtopic",
                        None,
                        true,
                        false,
                        fg,
                        muted,
                        hover_bg,
                        danger,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        this.set_session_subtopic(None, Some(sid_clear_sub.clone()), None, cx);
                    })),
                )
            })
            .child(
                Self::context_menu_row(
                    "ctx-menu-saved-pin".into(),
                    if rec.pinned {
                        "☆ Unpin Session"
                    } else {
                        "★ Pin Session"
                    },
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    cx.global_mut::<AppState>()
                        .workspace_sessions
                        .toggle_pin(&sid_pin);
                    notify_all_windows_workspace_sessions(cx);
                    cx.notify();
                })),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-saved-delete".into(),
                    "🗑 Delete from History",
                    None,
                    true,
                    true,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.delete_workspace_session(sid_del.clone(), window, cx);
                })),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn build_skill_context_menu(
        &self,
        skill: &DiscoveredSkill,
        _bg: gpui::Hsla,
        fg: gpui::Hsla,
        muted: gpui::Hsla,
        border: gpui::Hsla,
        hover_bg: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let danger = self.scheme.custom_color(CustomColor::Red).0.to_hsla();
        let selected_agent = self.ai_panel.selected_agent;
        let skill_draft = skill.clone();
        let skill_run = skill.clone();
        let skill_reveal = skill.skill_md_path.clone();
        let skill_copy = skill.skill_md_path.to_string_lossy().into_owned();

        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .px_2p5()
                    .py_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(fg)
                            .truncate()
                            .child(skill.name.clone()),
                    )
                    .child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .bg(fg.opacity(0.10))
                            .text_size(px(9.0))
                            .text_color(muted)
                            .child(skill.scope.label()),
                    ),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-skill-draft".into(),
                    format!("Open with Draft ({})", selected_agent.label()),
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.launch_skill(&skill_draft, TriggerMode::NoGatilho, window, cx);
                })),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-skill-run".into(),
                    format!("▶ Run Immediately ({})", selected_agent.label()),
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.context_menu = None;
                    this.launch_skill(&skill_run, TriggerMode::Immediate, window, cx);
                })),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .children(
                crate::ai_contexts::AgentProfile::PRIMARY_SKILL_AGENTS
                    .iter()
                    .map(|agent| {
                        let agent = *agent;
                        let s = skill.clone();
                        Self::context_menu_row(
                            SharedString::from(format!("ctx-menu-skill-with-{}", agent.id())),
                            format!("Launch with {} (draft)", agent.label()),
                            None,
                            true,
                            false,
                            fg,
                            muted,
                            hover_bg,
                            danger,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.context_menu = None;
                                this.launch_skill_with_agent(
                                    &s,
                                    agent,
                                    TriggerMode::NoGatilho,
                                    window,
                                    cx,
                                );
                            },
                        ))
                    }),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-skill-reveal".into(),
                    "Reveal SKILL.md in Finder",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.reveal_path_in_file_manager(&skill_reveal);
                    cx.notify();
                })),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-skill-copy".into(),
                    "Copy Skill Path",
                    None,
                    true,
                    false,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.copy_text_to_clipboard(skill_copy.clone(), None, cx);
                })),
            )
            .into_any_element()
    }
}

struct DragTabPreview {
    title: SharedString,
    pos: gpui::Point<gpui::Pixels>,
    _idx: usize,
}

impl Render for DragTabPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .font(crate::fonts::ui_font())
            .pl(self.pos.x - px(60.0))
            .pt(self.pos.y - px(14.0))
            .child(
                div()
                    .w(px(130.0))
                    .h(px(28.0))
                    .px_2p5()
                    .rounded_md()
                    .bg(gpui::black().opacity(0.75))
                    .text_color(gpui::white())
                    .text_xs()
                    .flex()
                    .items_center()
                    .justify_center()
                    .shadow_md()
                    .child(self.title.clone()),
            )
    }
}

struct DragCustomPreview {
    pos: gpui::Point<gpui::Pixels>,
}

impl Render for DragCustomPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .font(crate::fonts::ui_font())
            .pl(self.pos.x - px(40.0))
            .pt(self.pos.y - px(12.0))
            .child(
                div()
                    .w(px(90.0))
                    .h(px(24.0))
                    .rounded_md()
                    .bg(gpui::black().opacity(0.65))
                    .text_color(gpui::white())
                    .text_xs()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child("Move Tab"),
            )
    }
}

impl Focusable for TermWindow {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TermWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_scheme_with_window(window, cx);
        let visible_indices = self.visible_tab_indices(cx);
        let _ = &visible_indices;
        let window_width: f32 = window.viewport_size().width.into();
        let show_sidebar = !self.tty_only && self.ai_panel.sidebar_open && window_width >= 440.0;
        let show_tab_bar = self.view_mode == ViewMode::Terminal;
        let bg = self.scheme.background.to_hsla();
        let client_tiling = match window.window_decorations() {
            Decorations::Client { tiling } if !window.is_fullscreen() && !window.is_maximized() => {
                Some(tiling)
            }
            _ => None,
        };
        let border_col = self.scheme.titlebar_text.to_rgba(0.14);

        div()
            .id(("term-window", self.id))
            .font(crate::fonts::ui_font())
            .size_full()
            .relative()
            .bg(bg)
            .when_some(client_tiling, |d, tiling| {
                d.border_color(border_col)
                    .when(!tiling.top, |d| d.border_t_1())
                    .when(!tiling.bottom, |d| d.border_b_1())
                    .when(!tiling.left, |d| d.border_l_1())
                    .when(!tiling.right, |d| d.border_r_1())
            })
            .flex()
            .flex_col()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                this.new_tab(None, None, None, false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NewWindow, _, cx| {
                let cwd = this.active_focused_pane(cx).map(|t| {
                    t.read(cx)
                        .current_directory()
                        .to_string_lossy()
                        .into_owned()
                });
                spawn_new_window(None, cwd, None, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.close_active_pane_or_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitVertical, window, cx| {
                this.split_active_pane(SplitAxis::Vertical, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitHorizontal, window, cx| {
                this.split_active_pane(SplitAxis::Horizontal, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPaneUp, window, cx| {
                this.focus_pane_in_direction(PaneDirection::Up, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPaneDown, window, cx| {
                this.focus_pane_in_direction(PaneDirection::Down, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPaneLeft, window, cx| {
                this.focus_pane_in_direction(PaneDirection::Left, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPaneRight, window, cx| {
                this.focus_pane_in_direction(PaneDirection::Right, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusNextPane, window, cx| {
                this.cycle_split_pane(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPrevPane, window, cx| {
                this.cycle_split_pane(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DetachTabToWindow, window, cx| {
                if let Some(tab) = this.visible_current_tab(cx)
                    && let Some(idx) = this
                        .tabs
                        .iter()
                        .position(|t| t.read(cx).id == tab.read(cx).id)
                {
                    this.detach_tab_to_tty_window(idx, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &ReattachTabToMainWindow, window, cx| {
                    if let Some(tab) = this.visible_current_tab(cx)
                        && let Some(idx) = this
                            .tabs
                            .iter()
                            .position(|t| t.read(cx).id == tab.read(cx).id)
                    {
                        this.reattach_tab_to_main(idx, window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &CustomizeTab, window, cx| {
                if let Some(tab_id) = this.visible_current_tab(cx).map(|t| t.read(cx).id) {
                    this.open_customize_for_tab(tab_id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleCustomTabs, window, cx| {
                this.toggle_custom_tabs(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleOverview, window, cx| {
                this.toggle_overview(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleContextSidebar, window, cx| {
                this.toggle_context_sidebar(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusContextSearch, window, cx| {
                this.focus_context_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSkillLauncher, window, cx| {
                this.open_skill_launcher(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleMainMenu, _, cx| {
                this.menu_open = !this.menu_open;
                this.customize = None;
                cx.notify();
            }))
            .on_action(cx.listener(|_, _: &ToggleFullscreen, window, _| {
                window.toggle_fullscreen();
            }))
            .on_action(cx.listener(|_, _: &OpenPreferences, _, cx| {
                open_preferences_window(cx);
            }))
            .on_action(cx.listener(|_, _: &OpenShortcuts, _, cx| {
                open_shortcuts_window(cx);
            }))
            .on_action(cx.listener(|_, _: &OpenAbout, _, cx| {
                open_about_window(cx);
            }))
            .on_action(cx.listener(|this, _: &CopyAction, window, cx| {
                if let Some(pane) = this.active_focused_pane(cx)
                    && pane.read(cx).focus_handle.is_focused(window)
                {
                    pane.update(cx, |t, cx| t.copy_selection(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &PasteAction, window, cx| {
                if let Some(pane) = this.active_focused_pane(cx)
                    && pane.read(cx).focus_handle.is_focused(window)
                {
                    pane.update(cx, |t, cx| t.paste_clipboard(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAllAction, window, cx| {
                if let Some(pane) = this.active_focused_pane(cx)
                    && pane.read(cx).focus_handle.is_focused(window)
                {
                    pane.update(cx, |t, cx| t.select_all(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &FindAction, window, cx| {
                if let Some(pane) = this.active_focused_pane(cx) {
                    pane.update(cx, |t, cx| t.open_search(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_step(1, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_step(-1, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.zoom_step(0, cx)))
            .on_action(cx.listener(|this, _: &PrevTab, window, cx| {
                let vis = this.visible_tab_indices(cx);
                if let Some(pos) = vis.iter().position(|&i| i == this.active_index) {
                    let prev_pos = if pos == 0 { vis.len() - 1 } else { pos - 1 };
                    this.select_tab(vis[prev_pos], window, cx);
                } else if let Some(&first) = vis.first() {
                    this.select_tab(first, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                let vis = this.visible_tab_indices(cx);
                if let Some(pos) = vis.iter().position(|&i| i == this.active_index) {
                    let next_pos = (pos + 1) % vis.len();
                    this.select_tab(vis[next_pos], window, cx);
                } else if let Some(&first) = vis.first() {
                    this.select_tab(first, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &LastActiveTab, window, cx| {
                let vis = this.visible_tab_indices(cx);
                if let Some(prev_id) = this.previous_tab_id
                    && let Some(&idx) = vis.iter().find(|&&i| this.tabs[i].read(cx).id == prev_id)
                {
                    this.select_tab(idx, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &MoveTabLeft, _, cx| {
                let vis = this.visible_tab_indices(cx);
                if let Some(pos) = vis.iter().position(|&i| i == this.active_index)
                    && pos > 0
                {
                    this.move_tab(vis[pos], vis[pos - 1], cx);
                }
            }))
            .on_action(cx.listener(|this, _: &MoveTabRight, _, cx| {
                let vis = this.visible_tab_indices(cx);
                if let Some(pos) = vis.iter().position(|&i| i == this.active_index)
                    && pos + 1 < vis.len()
                {
                    this.move_tab(vis[pos], vis[pos + 1], cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab1, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).first() {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab2, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).get(1) {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab3, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).get(2) {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab4, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).get(3) {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab5, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).get(4) {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab6, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).get(5) {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab7, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).get(6) {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab8, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).get(7) {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab9, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).get(8) {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SwitchTab10, w, cx| {
                if let Some(&idx) = this.visible_tab_indices(cx).get(9) {
                    this.select_tab(idx, w, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.menu_open
                        || this.customize.is_some()
                        || this.context_menu.is_some()
                        || this.ai_panel.roots_popover_open
                    {
                        this.menu_open = false;
                        this.customize = None;
                        this.context_menu = None;
                        this.ai_panel.roots_popover_open = false;
                        this.focus_active_terminal(window, cx);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    if this.context_menu.is_some() || this.menu_open || this.customize.is_some() {
                        this.context_menu = None;
                        this.menu_open = false;
                        this.customize = None;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(Self::on_window_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_window_mouse_up))
            .child(self.render_headerbar(window, cx))
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .when(show_sidebar, |d| {
                        let accent = self.scheme.remote.to_hsla();
                        let line_col = self.scheme.foreground.to_hsla().opacity(0.12);
                        d.child(self.render_ai_sidebar(window_width, cx)).child(
                            div()
                                .id("sidebar-resize-handle")
                                .flex_shrink_0()
                                .w(px(5.0))
                                .h_full()
                                .cursor(CursorStyle::ResizeLeftRight)
                                .bg(line_col)
                                .hover(|s| s.bg(accent.opacity(0.65)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        this.resize_drag = Some(ResizeDrag::SidebarWidth {
                                            start_x: f32::from(ev.position.x),
                                            start_width: this.ai_panel.sidebar_width,
                                        });
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .when(show_tab_bar, |d| d.child(self.render_tab_bar(cx)))
                            .child(match self.view_mode {
                                ViewMode::Terminal => {
                                    let active_visible = self.visible_current_tab(cx).cloned();
                                    div()
                                        .flex_1()
                                        .w_full()
                                        .min_h_0()
                                        .when_some(active_visible, |d, tab| {
                                            d.child(
                                                self.render_active_terminal_canvas(tab, window, cx),
                                            )
                                        })
                                        .when(self.visible_current_tab(cx).is_none(), |d| {
                                            d.child(self.render_empty_context_panel(cx))
                                        })
                                        .into_any_element()
                                }
                                ViewMode::Overview => self.render_overview(cx).into_any_element(),
                                ViewMode::CustomTabs => {
                                    self.render_custom_tabs_page(cx).into_any_element()
                                }
                            }),
                    ),
            )
            .when(self.menu_open, |d| d.child(self.render_main_menu(cx)))
            .when_some(self.customize.as_ref(), |d, cust| {
                d.child(self.render_customize_popover(cust, cx))
            })
            .when_some(self.close_confirm.as_ref(), |d, confirm| {
                d.child(self.render_close_confirm(confirm, cx))
            })
            .children(self.render_ai_overlays(cx))
            .when_some(self.context_menu.as_ref(), |d, menu| {
                d.child(self.render_window_context_menu(menu, window, cx))
            })
            .when_some(client_tiling, |d, tiling| {
                d.children(self.render_resize_handles(tiling))
            })
    }
}
