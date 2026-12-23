//! Entry point: app setup, panic hook, window bootstrap.

mod agent_footer;
mod agent_hooks;
mod ai_contexts;
mod ai_contexts_view;
mod app_state;
mod assets;
mod config;
mod custom_tabs;
mod dialogs;
mod fonts;
mod i18n;
mod palette;
mod preferences;
mod shell;
mod split_pane;
mod terminal_backend;
mod terminal_view;
mod text_input;
mod window;
mod workspace_sessions;

use std::path::PathBuf;

use gpui::{App, AppContext, Menu, MenuItem, SystemMenuType, prelude::*};
use gpui_platform::application;

use crate::ai_contexts::{AgentProfile, expand_tilde};
use crate::app_state::{
    APP_ID, AppState, CloseTab, FocusContextSearch, NewTab, NewWindow, OpenAbout, OpenPreferences,
    OpenShortcuts, OpenSkillLauncher, QuitApp, ToggleContextSidebar, apply_app_appearance,
    register_keybindings, spawn_new_window, term_window_options,
};
use crate::assets::VelocittyAssets;
use crate::config::home_dir;
use crate::custom_tabs::CustomTabEntry;
use crate::i18n::tr;

struct CliOptions {
    cwd: Option<String>,
    title: Option<String>,
    command: Option<Vec<String>>,
    new_window: bool,
    new_tab: bool,
    contexts_roots: Vec<PathBuf>,
    context: Option<String>,
    agent: Option<String>,
}

fn resolve_cli_path(raw: &str) -> PathBuf {
    let p = expand_tilde(raw);
    if p.is_absolute() {
        p
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| home_dir())
            .join(p)
    }
}

fn parse_cli(args: &[String]) -> CliOptions {
    let mut cwd: Option<String> = None;
    let mut title: Option<String> = None;
    let mut command: Option<Vec<String>> = None;
    let mut new_window = false;
    let mut new_tab = false;
    let mut contexts_roots: Vec<PathBuf> = Vec::new();
    let mut context: Option<String> = None;
    let mut agent: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        let arg = &args[i];
        if arg == "-e" || arg == "--command" || arg == "--" {
            let rest = &args[i + 1..];
            if !rest.is_empty() {
                if arg != "--" && rest.len() == 1 {
                    command = shell_words::split(&rest[0]).ok().filter(|v| !v.is_empty());
                } else {
                    command = Some(rest.to_vec());
                }
            }
            break;
        } else if let Some(val) = arg.strip_prefix("--command=") {
            let mut cmd = shell_words::split(val).unwrap_or_else(|_| vec![val.to_string()]);
            cmd.extend(args[i + 1..].iter().cloned());
            if !cmd.is_empty() {
                command = Some(cmd);
            }
            break;
        } else if (arg == "-d" || arg == "--working-directory") && i + 1 < args.len() {
            cwd = Some(args[i + 1].clone());
            i += 2;
            continue;
        } else if let Some(val) = arg.strip_prefix("--working-directory=") {
            cwd = Some(val.to_string());
        } else if (arg == "-T" || arg == "--title") && i + 1 < args.len() {
            title = Some(args[i + 1].clone());
            i += 2;
            continue;
        } else if let Some(val) = arg.strip_prefix("--title=") {
            title = Some(val.to_string());
        } else if arg == "--contexts-root" && i + 1 < args.len() {
            contexts_roots.push(resolve_cli_path(&args[i + 1]));
            i += 2;
            continue;
        } else if let Some(val) = arg.strip_prefix("--contexts-root=") {
            contexts_roots.push(resolve_cli_path(val));
        } else if arg == "--context" && i + 1 < args.len() {
            context = Some(args[i + 1].clone());
            i += 2;
            continue;
        } else if let Some(val) = arg.strip_prefix("--context=") {
            context = Some(val.to_string());
        } else if arg == "--agent" && i + 1 < args.len() {
            agent = Some(args[i + 1].clone());
            i += 2;
            continue;
        } else if let Some(val) = arg.strip_prefix("--agent=") {
            agent = Some(val.to_string());
        } else if arg == "--new-window" {
            new_window = true;
        } else if arg == "--tab" {
            new_tab = true;
        }
        i += 1;
    }

    let resolved_cwd = cwd.map(|c| resolve_cli_path(&c).to_string_lossy().into_owned());

    CliOptions {
        cwd: resolved_cwd,
        title,
        command,
        new_window,
        new_tab,
        contexts_roots,
        context,
        agent,
    }
}

fn setup_app_menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("Velocitty").items([
            MenuItem::action(tr("About"), OpenAbout),
            MenuItem::separator(),
            MenuItem::action(tr("Preferences"), OpenPreferences),
            MenuItem::action(tr("Keyboard Shortcuts"), OpenShortcuts),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(tr("Quit"), QuitApp),
        ]),
        Menu::new(tr("Shell")).items([
            MenuItem::action(tr("New Tab"), NewTab),
            MenuItem::action(tr("New Window"), NewWindow),
            MenuItem::separator(),
            MenuItem::action("Toggle AI Contexts Sidebar", ToggleContextSidebar),
            MenuItem::action("Search AI Contexts", FocusContextSearch),
            MenuItem::action("Skill Launcher", OpenSkillLauncher),
            MenuItem::separator(),
            MenuItem::action(tr("Close Tab"), CloseTab),
        ]),
    ]);
}

fn open_startup_tabs_window(cx: &mut App) -> bool {
    let entries: Vec<CustomTabEntry> = {
        let state = cx.global_mut::<AppState>();
        if state.launched {
            return false;
        }
        state.launched = true;
        state
            .custom_tabs
            .entries
            .iter()
            .filter(|e| e.startup)
            .cloned()
            .collect()
    };
    if entries.is_empty() {
        return false;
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
            let mut win = window::TermWindow::new(win_id, window, cx);
            win.open_startup_entries(&entries, window, cx);
            win
        });
        cx.global_mut::<AppState>().windows.push(entity.downgrade());
        entity
    })
    .detach_and_log_err(cx);
    true
}

/// Appends every panic (message, location, thread, backtrace) to `<state_dir>/panic.log`.
/// Needed because panics inside AppKit callbacks abort the process with no output.
fn install_panic_log() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let dir = config::state_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("panic.log"))
        {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let _ = writeln!(
                f,
                "---- unix_time={secs} version={} thread={:?}\n{info}\n{}\n",
                env!("CARGO_PKG_VERSION"),
                std::thread::current().name(),
                std::backtrace::Backtrace::force_capture(),
            );
        }
        default_hook(info);
    }));
}

fn main() {
    install_panic_log();
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("agent-hook") {
        std::process::exit(agent_hooks::run_agent_hook_cli(&args));
    }
    let cli = parse_cli(&args);

    let app = application().with_assets(VelocittyAssets);
    app.on_reopen(|cx| {
        let windows = cx.windows();
        if windows.is_empty() {
            spawn_new_window(None, None, None, cx);
        } else {
            for handle in windows {
                let _ = handle.update(cx, |_, window, _| {
                    app_state::activate_and_deminiaturize(window);
                });
            }
        }
        cx.activate(true);
    });
    app.run(move |cx: &mut App| {
        fonts::setup(cx);
        agent_hooks::install_all_agent_hooks_for_current_exe();
        cx.set_app_identity(APP_ID, "Velocitty");
        let mut state = AppState::new();
        state.cli_contexts_roots = cli.contexts_roots.clone();
        state.cli_context_query = cli.context.clone();
        if let Some(raw_agent) = cli.agent.as_deref() {
            if let Some(parsed) = AgentProfile::parse(raw_agent) {
                state.cli_agent_override = Some(parsed);
            } else {
                let msg = format!(
                    "Invalid --agent '{raw_agent}'; expected agy, claude, copilot, or opencode. Falling back to default."
                );
                eprintln!("velocitty: {msg}");
                state.cli_warnings.push(msg);
            }
        }
        let (_, root_warnings) = state.effective_ai_roots();
        for w in &root_warnings {
            eprintln!("velocitty: {w}");
        }
        state.cli_warnings.extend(root_warnings);
        cx.set_global(state);
        apply_app_appearance(cx);
        register_keybindings(cx);
        setup_app_menus(cx);

        cx.on_action(|_: &QuitApp, cx| {
            let weak_windows = cx.global::<AppState>().windows.clone();
            for weak in weak_windows {
                let _ = weak.update(cx, |win, cx| {
                    win.record_all_tabs(cx);
                    win.hangup_all_tabs(cx);
                });
            }
            cx.quit();
        });
        cx.on_action(|_: &NewWindow, cx| {
            spawn_new_window(None, None, None, cx);
        });
        cx.on_action(|_: &OpenPreferences, cx| {
            app_state::open_preferences_window(cx);
        });
        cx.on_action(|_: &OpenShortcuts, cx| {
            app_state::open_shortcuts_window(cx);
        });
        cx.on_action(|_: &OpenAbout, cx| {
            app_state::open_about_window(cx);
        });

        let has_ai_cli = !cli.contexts_roots.is_empty()
            || cli.context.is_some()
            || cli.agent.is_some();
        let opened_startup = open_startup_tabs_window(cx);
        if !opened_startup
            || cli.new_window
            || cli.new_tab
            || cli.command.is_some()
            || cli.cwd.is_some()
            || has_ai_cli
        {
            spawn_new_window(cli.command, cli.cwd, cli.title, cx);
        }
        cx.activate(true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cli_extracts_ai_context_flags() {
        let args: Vec<String> = vec![
            "velocitty",
            "--contexts-root",
            "/tmp/Workspace",
            "--contexts-root=/tmp/Personal",
            "--context",
            "DevOps-Hub",
            "--agent=copilot",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let cli = parse_cli(&args);
        assert_eq!(
            cli.contexts_roots,
            vec![
                PathBuf::from("/tmp/Workspace"),
                PathBuf::from("/tmp/Personal")
            ]
        );
        assert_eq!(cli.context.as_deref(), Some("DevOps-Hub"));
        assert_eq!(cli.agent.as_deref(), Some("copilot"));
    }
}
