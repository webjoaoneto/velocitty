//! Global app state, gpui actions and window spawning helpers.

use std::path::PathBuf;

use gpui::{
    App, Bounds, Entity, Global, KeyBinding, WeakEntity, WindowAppearance, WindowBounds,
    WindowKind, WindowOptions, actions, prelude::*, px, size,
};

use crate::ai_contexts::{AgentProfile, ContextConfig, ContextRoot, resolve_effective_roots};
use crate::config::Settings;
use crate::custom_tabs::CustomTabsStore;
use crate::i18n::tr;
use crate::palette::{Palette, PaletteScheme, load_all_palettes, resolve_palette};
use crate::split_pane::TabSplitState;
use crate::terminal_view::TermTab;
use crate::window::TermWindow;
use crate::workspace_sessions::WorkspaceSessionsStore;

actions!(
    velocitty,
    [
        NewTab,
        NewWindow,
        CloseTab,
        SplitVertical,
        SplitHorizontal,
        FocusPaneUp,
        FocusPaneDown,
        FocusPaneLeft,
        FocusPaneRight,
        FocusNextPane,
        FocusPrevPane,
        DetachTabToWindow,
        ReattachTabToMainWindow,
        CustomizeTab,
        ToggleCustomTabs,
        ToggleOverview,
        ToggleContextSidebar,
        FocusContextSearch,
        OpenSkillLauncher,
        ToggleMainMenu,
        ToggleFullscreen,
        OpenPreferences,
        OpenShortcuts,
        OpenAbout,
        QuitApp,
        CopyAction,
        PasteAction,
        SelectAllAction,
        FindAction,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        PrevTab,
        NextTab,
        LastActiveTab,
        MoveTabLeft,
        MoveTabRight,
        SwitchTab1,
        SwitchTab2,
        SwitchTab3,
        SwitchTab4,
        SwitchTab5,
        SwitchTab6,
        SwitchTab7,
        SwitchTab8,
        SwitchTab9,
        SwitchTab10,
    ]
);

pub const APP_ID: &str = "velocitty";

fn base_window_options() -> WindowOptions {
    WindowOptions {
        app_id: Some(APP_ID.into()),
        ..Default::default()
    }
}

pub struct AppState {
    pub settings: Settings,
    pub palettes: Vec<Palette>,
    pub custom_tabs: CustomTabsStore,
    pub workspace_sessions: WorkspaceSessionsStore,
    pub ai_context_config: ContextConfig,
    pub cli_contexts_roots: Vec<PathBuf>,
    pub cli_context_query: Option<String>,
    pub cli_agent_override: Option<AgentProfile>,
    pub cli_warnings: Vec<String>,
    pub windows: Vec<WeakEntity<TermWindow>>,
    pub preferences_window: Option<gpui::WindowHandle<crate::preferences::PreferencesWindow>>,
    pub shortcuts_window: Option<gpui::WindowHandle<crate::dialogs::ShortcutsWindow>>,
    pub about_window: Option<gpui::WindowHandle<crate::dialogs::AboutWindow>>,
    pub next_tab_id: u64,
    pub next_window_id: u64,
    pub launched: bool,
}

impl Global for AppState {}

impl AppState {
    pub fn new() -> Self {
        Self {
            settings: Settings::load(),
            palettes: load_all_palettes(),
            custom_tabs: CustomTabsStore::load(),
            workspace_sessions: WorkspaceSessionsStore::load(),
            ai_context_config: ContextConfig::load(),
            cli_contexts_roots: Vec::new(),
            cli_context_query: None,
            cli_agent_override: None,
            cli_warnings: Vec::new(),
            windows: Vec::new(),
            preferences_window: None,
            shortcuts_window: None,
            about_window: None,
            next_tab_id: 1,
            next_window_id: 1,
            launched: false,
        }
    }

    pub fn effective_ai_roots(&self) -> (Vec<ContextRoot>, Vec<String>) {
        resolve_effective_roots(&self.ai_context_config, &self.cli_contexts_roots)
    }

    pub fn effective_agent_profile(&self) -> AgentProfile {
        self.cli_agent_override
            .unwrap_or(self.ai_context_config.selected_agent_profile)
    }

    pub fn alloc_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    pub fn alloc_window_id(&mut self) -> u64 {
        let id = self.next_window_id;
        self.next_window_id += 1;
        id
    }

    pub fn active_palette(&self) -> &Palette {
        resolve_palette(&self.palettes, &self.settings.palette)
    }

    pub fn scheme_for(&self, appearance: WindowAppearance) -> PaletteScheme {
        let system_is_dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        self.active_palette()
            .variant(self.settings.color_scheme, system_is_dark)
            .clone()
    }

    pub fn scheme_for_app(&self, cx: &App) -> PaletteScheme {
        self.scheme_for(cx.window_appearance())
    }

    pub fn is_entry_open(&self, entry_id: u64, cx: &App) -> bool {
        self.windows.iter().any(|weak| {
            weak.upgrade()
                .is_some_and(|w| w.read(cx).has_custom_entry(entry_id, cx))
        })
    }

    pub fn prune_windows(&mut self) {
        self.windows.retain(|w| w.upgrade().is_some());
    }
}

pub fn apply_app_appearance(cx: &mut App) {
    let target = match cx.global::<AppState>().settings.color_scheme {
        crate::config::ColorScheme::System => None,
        crate::config::ColorScheme::Light => Some(WindowAppearance::Light),
        crate::config::ColorScheme::Dark => Some(WindowAppearance::Dark),
    };
    cx.set_window_appearance(target);
}

pub fn notify_all_windows_settings(cx: &mut App) {
    apply_app_appearance(cx);
    cx.global_mut::<AppState>().settings.save();
    cx.defer(|cx| {
        let (weak_windows, prefs) = {
            let state = cx.global_mut::<AppState>();
            state.prune_windows();
            (state.windows.clone(), state.preferences_window)
        };
        for weak in weak_windows {
            let _ = weak.update(cx, |win, cx| {
                win.on_settings_updated(cx);
            });
        }
        if let Some(prefs) = prefs {
            let _ = prefs.update(cx, |win, window, cx| {
                win.sync_input_colors(
                    crate::preferences::appearance_is_dark(window.appearance()),
                    cx,
                );
                cx.notify();
            });
        }
    });
}

pub fn notify_all_windows_custom_tabs(cx: &mut App) {
    cx.defer(|cx| {
        let weak_windows = {
            let state = cx.global_mut::<AppState>();
            state.prune_windows();
            state.windows.clone()
        };
        for weak in weak_windows {
            let _ = weak.update(cx, |win, cx| {
                win.on_custom_tabs_updated(cx);
            });
        }
    });
}

pub fn notify_all_windows_ai_contexts(cx: &mut App) {
    cx.defer(|cx| {
        let weak_windows = {
            let state = cx.global_mut::<AppState>();
            state.prune_windows();
            state.windows.clone()
        };
        for weak in weak_windows {
            let _ = weak.update(cx, |win, cx| {
                win.on_ai_contexts_updated(cx);
            });
        }
    });
}

pub fn notify_all_windows_ai_preferences(cx: &mut App) {
    cx.defer(|cx| {
        let weak_windows = {
            let state = cx.global_mut::<AppState>();
            state.prune_windows();
            state.windows.clone()
        };
        for weak in weak_windows {
            let _ = weak.update(cx, |win, cx| {
                win.refresh_context_preferences(cx);
            });
        }
    });
}

pub fn notify_all_windows_workspace_sessions(cx: &mut App) {
    cx.defer(|cx| {
        let weak_windows = {
            let state = cx.global_mut::<AppState>();
            state.prune_windows();
            state.windows.clone()
        };
        for weak in weak_windows {
            let _ = weak.update(cx, |_, cx| cx.notify());
        }
    });
}

pub fn activate_and_deminiaturize(window: &mut gpui::Window) {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSView;
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        if let Ok(handle) = window.window_handle()
            && let RawWindowHandle::AppKit(appkit) = handle.as_raw()
        {
            // SAFETY: GPUI's AppKitWindowHandle.ns_view points to a valid NSView on the main thread.
            let ns_view = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
            if let Some(ns_window) = ns_view.window()
                && ns_window.isMiniaturized()
            {
                ns_window.deminiaturize(None);
            }
        }
    }
    window.activate_window();
}

pub fn open_preferences_window(cx: &mut App) {
    if let Some(handle) = cx.global::<AppState>().preferences_window
        && handle
            .update(cx, |_, window, _| {
                activate_and_deminiaturize(window);
            })
            .is_ok()
    {
        return;
    }
    let bounds = Bounds::centered(None, size(px(920.0), px(650.0)), cx);
    let task = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(860.0), px(520.0))),
            kind: WindowKind::Normal,
            #[cfg(target_os = "macos")]
            titlebar: Some(gpui::TitlebarOptions {
                title: None,
                appears_transparent: true,
                traffic_light_position: Some(gpui::point(px(16.0), px(16.0))),
            }),
            #[cfg(target_os = "macos")]
            window_background: gpui::WindowBackgroundAppearance::Blurred,
            ..base_window_options()
        },
        |window, cx| {
            window.set_window_title(tr("Preferences"));
            cx.new(|cx| crate::preferences::PreferencesWindow::new(window, cx))
        },
    );
    cx.spawn(async move |cx| {
        if let Ok(handle) = task.await {
            cx.update(|cx| {
                cx.global_mut::<AppState>().preferences_window = Some(handle);
            });
        }
    })
    .detach();
}

pub fn open_shortcuts_window(cx: &mut App) {
    if let Some(handle) = cx.global::<AppState>().shortcuts_window
        && handle
            .update(cx, |_, window, _| {
                activate_and_deminiaturize(window);
            })
            .is_ok()
    {
        return;
    }
    let bounds = Bounds::centered(None, size(px(500.0), px(640.0)), cx);
    let task = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(440.0), px(480.0))),
            kind: WindowKind::Normal,
            ..base_window_options()
        },
        |window, cx| {
            window.set_window_title(tr("Keyboard Shortcuts"));
            cx.new(|cx| crate::dialogs::ShortcutsWindow::new(window, cx))
        },
    );
    cx.spawn(async move |cx| {
        if let Ok(handle) = task.await {
            cx.update(|cx| {
                cx.global_mut::<AppState>().shortcuts_window = Some(handle);
            });
        }
    })
    .detach();
}

pub fn open_about_window(cx: &mut App) {
    if let Some(handle) = cx.global::<AppState>().about_window
        && handle
            .update(cx, |_, window, _| {
                activate_and_deminiaturize(window);
            })
            .is_ok()
    {
        return;
    }
    let bounds = Bounds::centered(None, size(px(420.0), px(340.0)), cx);
    let task = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            kind: WindowKind::Normal,
            is_resizable: false,
            ..base_window_options()
        },
        |window, cx| {
            window.set_window_title(tr("About"));
            cx.new(|cx| crate::dialogs::AboutWindow::new(window, cx))
        },
    );
    cx.spawn(async move |cx| {
        if let Ok(handle) = task.await {
            cx.update(|cx| {
                cx.global_mut::<AppState>().about_window = Some(handle);
            });
        }
    })
    .detach();
}

pub fn term_window_options(cols: u16, rows: u16, cx: &mut App) -> WindowOptions {
    let include_sidebar = cx.global::<AppState>().ai_context_config.sidebar_open;
    term_window_options_for(cols, rows, include_sidebar, cx)
}

pub fn term_window_options_for(
    cols: u16,
    rows: u16,
    include_sidebar: bool,
    cx: &mut App,
) -> WindowOptions {
    let extra_w = if include_sidebar {
        cx.global::<AppState>().ai_context_config.sidebar_width
    } else {
        0.0
    };
    let min_w = if extra_w > 0.0 { 760.0 } else { 520.0 };
    let approx_w = (cols as f32 * 8.4 + 28.0 + extra_w).clamp(min_w, 1520.0);
    let approx_h = (rows as f32 * 18.0 + 82.0).clamp(360.0, 960.0);
    let bounds = Bounds::centered(None, size(px(approx_w), px(approx_h)), cx);

    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(420.0), px(260.0))),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some("Velocitty".into()),
            appears_transparent: true,
            traffic_light_position: Some(gpui::point(px(12.0), px(12.0))),
        }),
        #[cfg(target_os = "linux")]
        window_decorations: Some(gpui::WindowDecorations::Client),
        ..base_window_options()
    }
}

pub fn spawn_new_window(
    command: Option<Vec<String>>,
    cwd: Option<String>,
    title: Option<String>,
    cx: &mut App,
) {
    let (cols, rows, win_id, tty_only) = {
        let state = cx.global_mut::<AppState>();
        state.prune_windows();
        let has_main = !state.windows.is_empty();
        (
            state.settings.default_columns,
            state.settings.default_rows,
            state.alloc_window_id(),
            has_main,
        )
    };
    let options = if tty_only {
        term_window_options_for(cols, rows, false, cx)
    } else {
        term_window_options(cols, rows, cx)
    };

    cx.open_window(options, move |window, cx| {
        let entity = cx.new(|cx| {
            let mut win = if tty_only {
                TermWindow::new_tty_only(win_id, window, cx)
            } else {
                TermWindow::new(win_id, window, cx)
            };
            win.open_initial_tab(command, cwd, title, window, cx);
            win
        });
        cx.global_mut::<AppState>().windows.push(entity.downgrade());
        entity
    })
    .detach_and_log_err(cx);
}

pub fn spawn_detached_tty_window(
    tab: Entity<TermTab>,
    split_state: Option<TabSplitState<Entity<TermTab>>>,
    cx: &mut App,
) {
    let (cols, rows, win_id) = {
        let state = cx.global_mut::<AppState>();
        (
            state.settings.default_columns,
            state.settings.default_rows,
            state.alloc_window_id(),
        )
    };
    let options = term_window_options_for(cols, rows, false, cx);

    cx.open_window(options, move |window, cx| {
        let entity = cx.new(|cx| {
            let mut win = TermWindow::new_tty_only(win_id, window, cx);
            win.attach_detached_tab(tab, split_state, window, cx);
            win
        });
        cx.global_mut::<AppState>().windows.push(entity.downgrade());
        entity
    })
    .detach_and_log_err(cx);
}

pub fn reattach_tab_to_main_window(
    primary: Entity<TermTab>,
    split_state: Option<TabSplitState<Entity<TermTab>>>,
    cx: &mut App,
) {
    let main_handle = cx.windows().into_iter().find_map(|h| {
        let wh = h.downcast::<TermWindow>()?;
        let is_main = wh.read(cx).ok().is_some_and(|w| !w.tty_only);
        is_main.then_some(wh)
    });
    if let Some(main_wh) = main_handle {
        let _ = main_wh.update(cx, |win, window, cx| {
            win.attach_detached_tab(primary, split_state, window, cx);
            activate_and_deminiaturize(window);
        });
        cx.activate(true);
        return;
    }

    let (cols, rows, win_id) = {
        let state = cx.global_mut::<AppState>();
        (
            state.settings.default_columns,
            state.settings.default_rows,
            state.alloc_window_id(),
        )
    };
    let options = term_window_options(cols, rows, cx);
    cx.open_window(options, move |window, cx| {
        let entity = cx.new(|cx| {
            let mut win = TermWindow::new(win_id, window, cx);
            win.attach_detached_tab(primary, split_state, window, cx);
            win
        });
        cx.global_mut::<AppState>().windows.push(entity.downgrade());
        entity
    })
    .detach_and_log_err(cx);
    cx.activate(true);
}

pub fn register_keybindings(cx: &mut App) {
    #[cfg(target_os = "macos")]
    let bindings = vec![
        KeyBinding::new("cmd-t", NewTab, None),
        KeyBinding::new("cmd-n", NewWindow, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-d", SplitVertical, None),
        KeyBinding::new("cmd-shift-d", SplitHorizontal, None),
        KeyBinding::new("cmd-alt-up", FocusPaneUp, None),
        KeyBinding::new("cmd-alt-down", FocusPaneDown, None),
        KeyBinding::new("cmd-alt-left", FocusPaneLeft, None),
        KeyBinding::new("cmd-alt-right", FocusPaneRight, None),
        KeyBinding::new("cmd-]", FocusNextPane, None),
        KeyBinding::new("cmd-[", FocusPrevPane, None),
        KeyBinding::new("cmd-alt-n", DetachTabToWindow, None),
        KeyBinding::new("cmd-alt-r", ReattachTabToMainWindow, None),
        KeyBinding::new("cmd-q", QuitApp, None),
        KeyBinding::new("cmd-,", OpenPreferences, None),
        KeyBinding::new("cmd-c", CopyAction, None),
        KeyBinding::new("cmd-v", PasteAction, None),
        KeyBinding::new("cmd-a", SelectAllAction, None),
        KeyBinding::new("cmd-f", FindAction, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        KeyBinding::new("cmd-/", OpenShortcuts, None),
        KeyBinding::new("cmd-shift-?", OpenShortcuts, None),
        KeyBinding::new("cmd-ctrl-f", ToggleFullscreen, None),
        KeyBinding::new("f11", ToggleFullscreen, None),
        KeyBinding::new("f2", CustomizeTab, None),
        KeyBinding::new("f3", ToggleCustomTabs, None),
        KeyBinding::new("f4", ToggleOverview, None),
        KeyBinding::new("f5", FocusContextSearch, None),
        KeyBinding::new("f6", OpenSkillLauncher, None),
        KeyBinding::new("cmd-b", ToggleContextSidebar, None),
        KeyBinding::new("cmd-k", FocusContextSearch, None),
        KeyBinding::new("cmd-shift-s", OpenSkillLauncher, None),
        KeyBinding::new("f10", ToggleMainMenu, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        KeyBinding::new("cmd-shift-]", NextTab, None),
        KeyBinding::new("cmd-shift-[", PrevTab, None),
        KeyBinding::new("ctrl-pageup", PrevTab, None),
        KeyBinding::new("ctrl-pagedown", NextTab, None),
        KeyBinding::new("ctrl-end", LastActiveTab, None),
        KeyBinding::new("ctrl-shift-pageup", MoveTabLeft, None),
        KeyBinding::new("ctrl-shift-pagedown", MoveTabRight, None),
        KeyBinding::new("alt-1", SwitchTab1, None),
        KeyBinding::new("alt-2", SwitchTab2, None),
        KeyBinding::new("alt-3", SwitchTab3, None),
        KeyBinding::new("alt-4", SwitchTab4, None),
        KeyBinding::new("alt-5", SwitchTab5, None),
        KeyBinding::new("alt-6", SwitchTab6, None),
        KeyBinding::new("alt-7", SwitchTab7, None),
        KeyBinding::new("alt-8", SwitchTab8, None),
        KeyBinding::new("alt-9", SwitchTab9, None),
        KeyBinding::new("alt-0", SwitchTab10, None),
        KeyBinding::new("cmd-1", SwitchTab1, None),
        KeyBinding::new("cmd-2", SwitchTab2, None),
        KeyBinding::new("cmd-3", SwitchTab3, None),
        KeyBinding::new("cmd-4", SwitchTab4, None),
        KeyBinding::new("cmd-5", SwitchTab5, None),
        KeyBinding::new("cmd-6", SwitchTab6, None),
        KeyBinding::new("cmd-7", SwitchTab7, None),
        KeyBinding::new("cmd-8", SwitchTab8, None),
        KeyBinding::new("cmd-9", SwitchTab9, None),
    ];

    #[cfg(not(target_os = "macos"))]
    let bindings = vec![
        KeyBinding::new("ctrl-shift-t", NewTab, None),
        KeyBinding::new("ctrl-shift-n", NewWindow, None),
        KeyBinding::new("ctrl-shift-w", CloseTab, None),
        KeyBinding::new("ctrl-shift-d", SplitVertical, None),
        KeyBinding::new("ctrl-shift-e", SplitHorizontal, None),
        KeyBinding::new("ctrl-alt-up", FocusPaneUp, None),
        KeyBinding::new("ctrl-alt-down", FocusPaneDown, None),
        KeyBinding::new("ctrl-alt-left", FocusPaneLeft, None),
        KeyBinding::new("ctrl-alt-right", FocusPaneRight, None),
        KeyBinding::new("ctrl-alt-]", FocusNextPane, None),
        KeyBinding::new("ctrl-alt-[", FocusPrevPane, None),
        KeyBinding::new("ctrl-alt-n", DetachTabToWindow, None),
        KeyBinding::new("ctrl-alt-r", ReattachTabToMainWindow, None),
        KeyBinding::new("ctrl-shift-q", QuitApp, None),
        KeyBinding::new("ctrl-,", OpenPreferences, None),
        KeyBinding::new("ctrl-shift-c", CopyAction, None),
        KeyBinding::new("ctrl-shift-v", PasteAction, None),
        KeyBinding::new("ctrl-shift-a", SelectAllAction, None),
        KeyBinding::new("ctrl-shift-f", FindAction, None),
        KeyBinding::new("ctrl-=", ZoomIn, None),
        KeyBinding::new("ctrl-+", ZoomIn, None),
        KeyBinding::new("ctrl--", ZoomOut, None),
        KeyBinding::new("ctrl-0", ZoomReset, None),
        KeyBinding::new("ctrl-shift-?", OpenShortcuts, None),
        KeyBinding::new("f11", ToggleFullscreen, None),
        KeyBinding::new("f2", CustomizeTab, None),
        KeyBinding::new("f3", ToggleCustomTabs, None),
        KeyBinding::new("f4", ToggleOverview, None),
        KeyBinding::new("f5", FocusContextSearch, None),
        KeyBinding::new("f6", OpenSkillLauncher, None),
        KeyBinding::new("ctrl-shift-b", ToggleContextSidebar, None),
        KeyBinding::new("ctrl-shift-k", FocusContextSearch, None),
        KeyBinding::new("ctrl-shift-s", OpenSkillLauncher, None),
        KeyBinding::new("f10", ToggleMainMenu, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        KeyBinding::new("ctrl-pageup", PrevTab, None),
        KeyBinding::new("ctrl-pagedown", NextTab, None),
        KeyBinding::new("ctrl-end", LastActiveTab, None),
        KeyBinding::new("ctrl-shift-pageup", MoveTabLeft, None),
        KeyBinding::new("ctrl-shift-pagedown", MoveTabRight, None),
        KeyBinding::new("alt-1", SwitchTab1, None),
        KeyBinding::new("alt-2", SwitchTab2, None),
        KeyBinding::new("alt-3", SwitchTab3, None),
        KeyBinding::new("alt-4", SwitchTab4, None),
        KeyBinding::new("alt-5", SwitchTab5, None),
        KeyBinding::new("alt-6", SwitchTab6, None),
        KeyBinding::new("alt-7", SwitchTab7, None),
        KeyBinding::new("alt-8", SwitchTab8, None),
        KeyBinding::new("alt-9", SwitchTab9, None),
        KeyBinding::new("alt-0", SwitchTab10, None),
    ];

    cx.bind_keys(bindings);
}
