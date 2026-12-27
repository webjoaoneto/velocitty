//! Preferences, shortcuts and about windows.

use gpui::{
    Context, Entity, FocusHandle, Focusable, Hsla, KeyDownEvent, MouseButton, SharedString, Window,
    WindowAppearance, div, font, prelude::*, px, rgb, svg,
};

use crate::app_state::{AppState, notify_all_windows_settings};
use crate::config::{ColorScheme, CursorBlink, CursorShape, LaunchAction, ScrollbarVisibility};
use crate::i18n::tr;
use crate::palette::{CustomColor, Palette, PaletteScheme};
use crate::shell::installed_shells;
use crate::text_input::TextInput;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrefsTab {
    Appearance,
    Windows,
    Scrolling,
    Shell,
}

pub fn appearance_is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

pub struct PreferencesWindow {
    focus_handle: FocusHandle,
    active_tab: PrefsTab,
    available_fonts: Vec<String>,
    font_picker_open: bool,
    font_search_input: Entity<TextInput>,
    font_search_query: String,
    startup_cmd_input: Entity<TextInput>,
    last_is_dark: Option<bool>,
}

impl PreferencesWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_input_colors(appearance_is_dark(window.appearance()), cx);
            cx.notify();
        })
        .detach();

        let startup_command = cx.global::<AppState>().settings.startup_command.clone();

        let mut available_fonts = window.text_system().all_font_names();
        available_fonts.sort_unstable_by(|a, b| {
            let a_mono = looks_monospace(a);
            let b_mono = looks_monospace(b);
            b_mono
                .cmp(&a_mono)
                .then_with(|| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()))
        });
        available_fonts.dedup();

        let is_dark = appearance_is_dark(window.appearance());
        let (text_col, bg_col, border_col, focus_col) = input_theme(is_dark);

        let weak = cx.weak_entity();
        let font_search_input = cx.new(|cx| {
            let mut input = TextInput::new(tr("Search"), cx);
            input.apply_colors(text_col, bg_col, border_col, focus_col);
            input
                .on_change({
                    let weak = weak.clone();
                    move |text, _, cx| {
                        let q = text.to_string();
                        let _ = weak.update(cx, |this, cx| {
                            this.font_search_query = q;
                            cx.notify();
                        });
                    }
                })
                .on_escape({
                    let weak = weak.clone();
                    move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.font_picker_open = false;
                            this.focus_handle.focus(window, cx);
                            cx.notify();
                        });
                    }
                })
        });

        let startup_cmd_input = cx.new(|cx| {
            let mut input = TextInput::new("fastfetch; echo;", cx).with_text(startup_command);
            input.apply_colors(text_col, bg_col, border_col, focus_col);
            input.on_change(|text, _, cx| {
                cx.global_mut::<AppState>().settings.startup_command = text.to_string();
                notify_all_windows_settings(cx);
            })
        });

        Self {
            focus_handle,
            active_tab: PrefsTab::Appearance,
            available_fonts,
            font_picker_open: false,
            font_search_input,
            font_search_query: String::new(),
            startup_cmd_input,
            last_is_dark: Some(is_dark),
        }
    }

    pub fn sync_input_colors(&mut self, is_dark: bool, cx: &mut Context<Self>) {
        if self.last_is_dark == Some(is_dark) {
            return;
        }
        self.last_is_dark = Some(is_dark);
        let (text_col, bg_col, border_col, focus_col) = input_theme(is_dark);
        self.font_search_input.update(cx, |input, cx| {
            input.apply_colors(text_col, bg_col, border_col, focus_col);
            cx.notify();
        });
        self.startup_cmd_input.update(cx, |input, cx| {
            input.apply_colors(text_col, bg_col, border_col, focus_col);
            cx.notify();
        });
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            if self.font_picker_open {
                self.font_picker_open = false;
                cx.notify();
                return;
            }
            window.remove_window();
        }
    }

    fn render_appearance(&self, is_dark: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let state = cx.global::<AppState>();
        let settings = state.settings.clone();
        let palettes = state.palettes.clone();
        let (card_bg, fg, muted, border, accent) = card_theme(is_dark);
        let system_dark = is_dark;

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(section_header(tr("Palette"), muted))
            .child(
                div()
                    .p_3()
                    .rounded_lg()
                    .bg(card_bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(choice_row(
                        "scheme",
                        tr("Follow System Style"),
                        &[
                            (ColorScheme::System, tr("Follow System")),
                            (ColorScheme::Light, tr("Light Style")),
                            (ColorScheme::Dark, tr("Dark Style")),
                        ],
                        settings.color_scheme,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.color_scheme = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child({
                        let mut grid = div().w_full().grid().grid_cols(3).gap_3();
                        for palette in palettes {
                            let selected = palette.id == settings.palette;
                            let scheme = palette.variant(settings.color_scheme, system_dark);
                            grid = grid.child(render_palette_card(
                                &palette, scheme, selected, fg, accent, cx,
                            ));
                        }
                        grid
                    }),
            )
            .child(section_header(tr("Text"), muted))
            .child(
                div()
                    .rounded_lg()
                    .bg(card_bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .child(switch_row(
                        "use-sys-font",
                        tr("Use System _Font"),
                        None,
                        settings.use_system_font,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.use_system_font = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .when(!settings.use_system_font, |d| {
                        let current_font = settings.font_family.clone();
                        let display_font: SharedString = if current_font.trim().is_empty() {
                            crate::config::default_monospace_family().into()
                        } else {
                            current_font.clone().into()
                        };
                        d.child(div().h(px(1.0)).bg(border))
                            .child(
                                div()
                                    .px_4()
                                    .py_2p5()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_4()
                                    .child(div().text_sm().child(tr("Font")))
                                    .child(
                                        div()
                                            .id("font-dropdown-btn")
                                            .w(px(240.0))
                                            .h(px(30.0))
                                            .px_2p5()
                                            .rounded_md()
                                            .bg(fg.opacity(0.08))
                                            .hover(|s| s.bg(fg.opacity(0.14)))
                                            .border_1()
                                            .border_color(if self.font_picker_open {
                                                accent
                                            } else {
                                                border
                                            })
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font(font(display_font.clone()))
                                                    .truncate()
                                                    .child(display_font),
                                            )
                                            .child(
                                                svg()
                                                    .path("icons/down.svg")
                                                    .size(px(12.0))
                                                    .text_color(muted),
                                            )
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.font_picker_open = !this.font_picker_open;
                                                if this.font_picker_open {
                                                    this.font_search_query.clear();
                                                    this.font_search_input
                                                        .update(cx, |inp, cx| inp.set_text("", cx));
                                                    let focus = this
                                                        .font_search_input
                                                        .read(cx)
                                                        .focus_handle
                                                        .clone();
                                                    focus.focus(window, cx);
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(div().h(px(1.0)).bg(border))
                            .child(stepper_row(
                                "font-size",
                                "Font Size",
                                format!("{:.0} pt", settings.font_size),
                                fg,
                                muted,
                                cx,
                                |delta, cx| {
                                    let s = &mut cx.global_mut::<AppState>().settings;
                                    s.font_size = (s.font_size + delta as f32).clamp(6.0, 48.0);
                                    notify_all_windows_settings(cx);
                                },
                            ))
                    })
                    .child(div().h(px(1.0)).bg(border))
                    .child(stepper_row(
                        "line-spacing",
                        tr("Line Spacing"),
                        format!("{:.1}", settings.line_spacing),
                        fg,
                        muted,
                        cx,
                        |delta, cx| {
                            let s = &mut cx.global_mut::<AppState>().settings;
                            s.line_spacing =
                                ((s.line_spacing + delta as f32 * 0.1) * 10.0).round() / 10.0;
                            s.clamp();
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(stepper_row(
                        "col-spacing",
                        tr("Column Spacing"),
                        format!("{:.1}", settings.column_spacing),
                        fg,
                        muted,
                        cx,
                        |delta, cx| {
                            let s = &mut cx.global_mut::<AppState>().settings;
                            s.column_spacing =
                                ((s.column_spacing + delta as f32 * 0.1) * 10.0).round() / 10.0;
                            s.clamp();
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "bold-bright",
                        tr("Bright Colors for Bold"),
                        None,
                        settings.bold_is_bright,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.bold_is_bright = val;
                            notify_all_windows_settings(cx);
                        },
                    )),
            )
    }

    fn render_windows(&self, is_dark: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<AppState>().settings.clone();
        let (card_bg, fg, muted, border, accent) = card_theme(is_dark);

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(section_header(tr("Windows"), muted))
            .child(
                div()
                    .rounded_lg()
                    .bg(card_bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .child(stepper_row(
                        "def-cols",
                        tr("Columns"),
                        format!("{}", settings.default_columns),
                        fg,
                        muted,
                        cx,
                        |delta, cx| {
                            let s = &mut cx.global_mut::<AppState>().settings;
                            s.default_columns =
                                (s.default_columns as i32 + delta * 4).clamp(20, 400) as u16;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(stepper_row(
                        "def-rows",
                        tr("Rows"),
                        format!("{}", settings.default_rows),
                        fg,
                        muted,
                        cx,
                        |delta, cx| {
                            let s = &mut cx.global_mut::<AppState>().settings;
                            s.default_rows =
                                (s.default_rows as i32 + delta * 2).clamp(5, 200) as u16;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(choice_row(
                        "launch-action",
                        tr("New Terminal Opens"),
                        &[
                            (LaunchAction::Tab, tr("In a Tab")),
                            (LaunchAction::Window, tr("In a Window")),
                        ],
                        settings.launch_action,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.launch_action = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(choice_row(
                        "win-folders",
                        tr("Shorten Paths"),
                        &[
                            (0u8, tr("Don't Shorten")),
                            (1, tr("Last Folder")),
                            (2, tr("Last Two Folders")),
                            (3, tr("Last Three Folders")),
                        ],
                        settings.window_folders,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.window_folders = val;
                            notify_all_windows_settings(cx);
                        },
                    )),
            )
            .child(section_header(tr("Tabs"), muted))
            .child(
                div()
                    .rounded_lg()
                    .bg(card_bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .child(choice_row(
                        "tab-folders",
                        tr("Shorten Paths"),
                        &[
                            (0u8, tr("Don't Shorten")),
                            (1, tr("Last Folder")),
                            (2, tr("Last Two Folders")),
                            (3, tr("Last Three Folders")),
                        ],
                        settings.tab_folders,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.tab_folders = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "highlight-running",
                        tr("Highlight Running Commands"),
                        Some(tr(
                            "Color the tab and the headerbar while a command is running",
                        )),
                        settings.highlight_running,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.highlight_running = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "show-agent-footer",
                        tr("Show Agent Footer"),
                        Some(tr(
                            "Footer with state, model and token usage of the active agent",
                        )),
                        settings.show_agent_footer,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.show_agent_footer = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "show-skills-sidebar",
                        tr("Show Skills Panel in Sidebar"),
                        Some(tr(
                            "Display the collapsible Skills panel at the bottom of the sidebar",
                        )),
                        settings.show_skills_sidebar,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.show_skills_sidebar = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "highlight-sessions",
                        tr("Highlight Remote and Admin Sessions"),
                        Some(tr(
                            "Color the tab and the headerbar for remote and admin sessions",
                        )),
                        settings.highlight_sessions,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.highlight_sessions = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "visual-bell",
                        tr("Visual Bell"),
                        Some(tr("Flash the headerbar when a program rings the bell")),
                        settings.visual_bell,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.visual_bell = val;
                            notify_all_windows_settings(cx);
                        },
                    )),
            )
    }

    fn render_scrolling(&self, is_dark: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<AppState>().settings.clone();
        let (card_bg, fg, muted, border, accent) = card_theme(is_dark);

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(section_header(tr("Scrolling"), muted))
            .child(
                div()
                    .rounded_lg()
                    .bg(card_bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .child(choice_row(
                        "scrollbars",
                        tr("Scrollbars"),
                        &[
                            (ScrollbarVisibility::System, tr("Use System Scrollbars")),
                            (ScrollbarVisibility::Always, tr("Always Visible")),
                            (ScrollbarVisibility::Never, tr("Hidden")),
                        ],
                        settings.scrollbars,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.scrollbars = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "copy-on-select",
                        tr("Copy text to the clipboard when selected"),
                        None,
                        settings.copy_on_select,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.copy_on_select = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "scroll-keystroke",
                        tr("Scroll to the bottom when you press a key"),
                        None,
                        settings.scroll_on_keystroke,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.scroll_on_keystroke = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "scroll-output",
                        tr("Scroll to the bottom when new output is printed"),
                        None,
                        settings.scroll_on_output,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.scroll_on_output = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(switch_row(
                        "limit-scrollback",
                        tr("Limit the number of printed lines"),
                        None,
                        settings.limit_scrollback,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.limit_scrollback = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .when(settings.limit_scrollback, |d| {
                        d.child(div().h(px(1.0)).bg(border)).child(stepper_row(
                            "scrollback-lines",
                            tr("Lines"),
                            format!("{}", settings.scrollback_lines),
                            fg,
                            muted,
                            cx,
                            |delta, cx| {
                                let s = &mut cx.global_mut::<AppState>().settings;
                                s.scrollback_lines = (s.scrollback_lines as i64
                                    + delta as i64 * 1000)
                                    .clamp(0, 1_000_000)
                                    as usize;
                                notify_all_windows_settings(cx);
                            },
                        ))
                    }),
            )
    }

    fn render_shell(&self, is_dark: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = cx.global::<AppState>().settings.clone();
        let (card_bg, fg, muted, border, accent) = card_theme(is_dark);

        let mut shells = vec![(String::new(), tr("System Default").to_string())];
        shells.extend(installed_shells());
        if !settings.shell.is_empty() && !shells.iter().any(|(p, _)| p == &settings.shell) {
            shells.push((settings.shell.clone(), settings.shell.clone()));
        }

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(section_header(tr("Shell"), muted))
            .child(
                div()
                    .rounded_lg()
                    .bg(card_bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px_4()
                            .py_2p5()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(div().text_sm().child(tr("Shell")))
                            .child(div().flex().flex_wrap().gap_1p5().children(
                                shells.into_iter().enumerate().map(|(idx, (path, label))| {
                                    let active = settings.shell == path;
                                    div()
                                        .id(("shell-opt", idx))
                                        .px_2p5()
                                        .py_1()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .text_xs()
                                        .bg(if active { accent } else { fg.opacity(0.08) })
                                        .text_color(if active { gpui::white() } else { fg })
                                        .child(label)
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.global_mut::<AppState>().settings.shell =
                                                path.clone();
                                            notify_all_windows_settings(cx);
                                        }))
                                }),
                            )),
                    )
                    .child(div().h(px(1.0)).bg(border))
                    .child(
                        div()
                            .px_4()
                            .py_2p5()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(div().text_sm().child(tr("Startup Command")))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(muted)
                                            .child(tr("Command to run at start")),
                                    ),
                            )
                            .child(div().w(px(240.0)).child(self.startup_cmd_input.clone())),
                    ),
            )
            .child(section_header(tr("Prompt"), muted))
            .child(
                div()
                    .rounded_lg()
                    .bg(card_bg)
                    .border_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .child(choice_row(
                        "cursor-shape",
                        tr("Cursor Shape"),
                        &[
                            (CursorShape::Block, tr("Block")),
                            (CursorShape::IBeam, tr("I-Beam")),
                            (CursorShape::Underline, tr("Underline")),
                        ],
                        settings.cursor_shape,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.cursor_shape = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(choice_row(
                        "cursor-blink",
                        tr("Cursor Blinking"),
                        &[
                            (CursorBlink::System, tr("Follow System")),
                            (CursorBlink::On, tr("Enabled")),
                            (CursorBlink::Off, tr("Disabled")),
                        ],
                        settings.cursor_blink,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.cursor_blink = val;
                            notify_all_windows_settings(cx);
                        },
                    ))
                    .child(div().h(px(1.0)).bg(border))
                    .child(choice_row(
                        "prompt-folders",
                        tr("Shorten Paths"),
                        &[
                            (0u8, tr("Don't Shorten")),
                            (1, tr("Last Folder")),
                            (2, tr("Last Two Folders")),
                            (3, tr("Last Three Folders")),
                        ],
                        settings.prompt_folders,
                        fg,
                        muted,
                        accent,
                        cx,
                        |val, cx| {
                            cx.global_mut::<AppState>().settings.prompt_folders = val;
                            notify_all_windows_settings(cx);
                        },
                    )),
            )
    }
}

impl Focusable for PreferencesWindow {
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PreferencesWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_dark = appearance_is_dark(window.appearance());
        self.sync_input_colors(is_dark, cx);
        let theme = ui_theme(is_dark);
        let sidebar_bg = theme.sidebar_bg;
        let content_bg = theme.content_bg;
        let fg = theme.fg;
        let muted = theme.muted;
        let border = theme.border;

        let nav_items = [
            (
                PrefsTab::Appearance,
                "icons/prefs-appearance.svg",
                tr("Appearance"),
            ),
            (
                PrefsTab::Windows,
                "icons/prefs-windows.svg",
                tr("Windows and Tabs"),
            ),
            (
                PrefsTab::Scrolling,
                "icons/prefs-scrolling.svg",
                tr("Scrolling"),
            ),
            (PrefsTab::Shell, "icons/prefs-shell.svg", tr("Shell")),
        ];

        let title = match self.active_tab {
            PrefsTab::Appearance => tr("Appearance"),
            PrefsTab::Windows => tr("Windows and Tabs"),
            PrefsTab::Scrolling => tr("Scrolling"),
            PrefsTab::Shell => tr("Shell"),
        };

        let active_bg = fg.opacity(if is_dark { 0.12 } else { 0.07 });
        let hover_bg = fg.opacity(if is_dark { 0.06 } else { 0.04 });

        div()
            .id("preferences-window")
            .font(crate::fonts::ui_font())
            .size_full()
            .relative()
            .flex()
            .text_color(fg)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.font_picker_open {
                        this.font_picker_open = false;
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .w(px(210.0))
                    .h_full()
                    .bg(sidebar_bg)
                    .border_r_1()
                    .border_color(border)
                    .flex()
                    .flex_col()
                    .when(cfg!(target_os = "macos"), |d| {
                        d.child(div().h(px(46.0)).w_full()).child(
                            div()
                                .px_3p5()
                                .pb_1p5()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(muted)
                                .child(tr("Preferences")),
                        )
                    })
                    .when(!cfg!(target_os = "macos"), |d| {
                        d.child(
                            div()
                                .px_4()
                                .py_3p5()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_base()
                                .child(tr("Preferences")),
                        )
                    })
                    .child(div().px_2p5().flex().flex_col().gap_0p5().children(
                        nav_items.into_iter().map(|(tab, icon, label)| {
                            let active = self.active_tab == tab;
                            div()
                                .id(("prefs-nav", tab as usize))
                                .px_2p5()
                                .h(px(30.0))
                                .rounded(px(7.0))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2p5()
                                .text_sm()
                                .bg(if active {
                                    active_bg
                                } else {
                                    gpui::transparent_black()
                                })
                                .hover(move |s| {
                                    if active {
                                        s.bg(active_bg)
                                    } else {
                                        s.bg(hover_bg)
                                    }
                                })
                                .text_color(if active { fg } else { fg.opacity(0.78) })
                                .font_weight(if active {
                                    gpui::FontWeight::MEDIUM
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .child(
                                    svg()
                                        .path(icon)
                                        .size(px(15.0))
                                        .flex_shrink_0()
                                        .text_color(if active { fg } else { muted }),
                                )
                                .child(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.active_tab = tab;
                                    cx.notify();
                                }))
                        }),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .bg(content_bg)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(if cfg!(target_os = "macos") {
                                46.0
                            } else {
                                48.0
                            }))
                            .px_6()
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(border)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_base()
                            .child(title),
                    )
                    .child(
                        div()
                            .id("prefs-content-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .p_5()
                            .child(match self.active_tab {
                                PrefsTab::Appearance => {
                                    self.render_appearance(is_dark, cx).into_any_element()
                                }
                                PrefsTab::Windows => {
                                    self.render_windows(is_dark, cx).into_any_element()
                                }
                                PrefsTab::Scrolling => {
                                    self.render_scrolling(is_dark, cx).into_any_element()
                                }
                                PrefsTab::Shell => {
                                    self.render_shell(is_dark, cx).into_any_element()
                                }
                            }),
                    ),
            )
            .when(self.font_picker_open, |d| {
                d.child(self.render_font_picker(is_dark, cx))
            })
    }
}

impl PreferencesWindow {
    fn render_font_picker(&self, is_dark: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let (card_bg, fg, muted, border, accent) = card_theme(is_dark);
        let current = cx.global::<AppState>().settings.font_family.clone();
        let query = self.font_search_query.trim().to_ascii_lowercase();
        let filtered: Vec<&String> = self
            .available_fonts
            .iter()
            .filter(|name| query.is_empty() || name.to_ascii_lowercase().contains(&query))
            .take(150)
            .collect();

        div()
            .id("font-picker-popover")
            .absolute()
            .right(px(24.0))
            .bottom(px(56.0))
            .w(px(300.0))
            .h(px(320.0))
            .p_2p5()
            .rounded_xl()
            .bg(card_bg)
            .border_1()
            .border_color(border)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.font_search_input.clone())
            .child(
                div()
                    .id("font-picker-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(filtered.into_iter().enumerate().map(|(idx, family)| {
                        let selected = *family == current;
                        let family_owned = family.clone();
                        let label: SharedString = family.clone().into();
                        let is_mono = looks_monospace(family);
                        div()
                            .id(("font-opt", idx))
                            .px_2p5()
                            .py_1p5()
                            .rounded_md()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .bg(if selected {
                                accent.opacity(0.22)
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(fg.opacity(0.08)))
                            .child(
                                div()
                                    .text_sm()
                                    .font(font(label.clone()))
                                    .text_color(fg)
                                    .truncate()
                                    .child(label),
                            )
                            .when(is_mono, |d| {
                                d.child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(fg.opacity(0.08))
                                        .text_xs()
                                        .text_color(muted)
                                        .child("mono"),
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.global_mut::<AppState>().settings.font_family =
                                    family_owned.clone();
                                this.font_picker_open = false;
                                this.focus_handle.focus(window, cx);
                                notify_all_windows_settings(cx);
                                cx.notify();
                            }))
                    })),
            )
    }
}

fn looks_monospace(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const HINTS: &[&str] = &[
        "mono",
        "code",
        "console",
        "courier",
        "menlo",
        "monaco",
        "hack",
        "iosevka",
        "fira",
        "jetbrains",
        "meslo",
        "consolas",
        "cascadia",
        "inconsolata",
        "fantasque",
        "andale",
        "terminus",
        "fixed",
        "victor",
        "geist",
        "berkeley",
        "ibm plex",
        "recursive",
    ];
    HINTS.iter().any(|h| lower.contains(h))
}

pub(crate) struct UiTheme {
    pub sidebar_bg: Hsla,
    pub content_bg: gpui::Rgba,
    pub card_bg: gpui::Rgba,
    pub input_bg: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub border: Hsla,
    pub accent: Hsla,
}

pub(crate) fn ui_theme(is_dark: bool) -> UiTheme {
    if cfg!(target_os = "macos") {
        let fg: Hsla = if is_dark {
            rgb(0xf5f5f7).into()
        } else {
            rgb(0x1d1d1f).into()
        };
        let (sidebar_bg, content_bg, card_bg, input_bg, accent) = if is_dark {
            (
                Hsla::from(rgb(0x262626)).opacity(0.68),
                rgb(0x1e1e1e),
                rgb(0x2c2c2e),
                rgb(0x1c1c1e).into(),
                rgb(0x0a84ff).into(),
            )
        } else {
            (
                Hsla::from(rgb(0xececef)).opacity(0.68),
                rgb(0xf5f5f7),
                rgb(0xffffff),
                rgb(0xefeff1).into(),
                rgb(0x007aff).into(),
            )
        };
        return UiTheme {
            sidebar_bg,
            content_bg,
            card_bg,
            input_bg,
            fg,
            muted: fg.opacity(0.58),
            border: fg.opacity(if is_dark { 0.09 } else { 0.08 }),
            accent,
        };
    }

    let fg: Hsla = if is_dark {
        rgb(0xf2f2f7).into()
    } else {
        rgb(0x1c1c1e).into()
    };
    let (sidebar_bg, content_bg, card_bg, input_bg) = if is_dark {
        (
            rgb(0x232328).into(),
            rgb(0x1b1b1f),
            rgb(0x27272d),
            rgb(0x1b1b1f).into(),
        )
    } else {
        (
            rgb(0xebebef).into(),
            rgb(0xf6f6f8),
            rgb(0xffffff),
            rgb(0xf0f0f3).into(),
        )
    };
    UiTheme {
        sidebar_bg,
        content_bg,
        card_bg,
        input_bg,
        fg,
        muted: fg.opacity(0.6),
        border: fg.opacity(0.11),
        accent: rgb(0x3584e4).into(),
    }
}

fn card_theme(is_dark: bool) -> (gpui::Rgba, Hsla, Hsla, Hsla, Hsla) {
    let t = ui_theme(is_dark);
    (t.card_bg, t.fg, t.muted, t.border, t.accent)
}

fn input_theme(is_dark: bool) -> (Hsla, Hsla, Hsla, Hsla) {
    let t = ui_theme(is_dark);
    (t.fg, t.input_bg, t.fg.opacity(0.16), t.accent)
}

fn section_header(title: &'static str, color: Hsla) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(color)
        .child(title)
}

fn switch_row(
    id: &'static str,
    title: &'static str,
    subtitle: Option<&'static str>,
    value: bool,
    fg: Hsla,
    muted: Hsla,
    accent: Hsla,
    cx: &mut Context<PreferencesWindow>,
    on_toggle: impl Fn(bool, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .px_4()
        .py_2p5()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .child(div().text_sm().text_color(fg).child(title))
                .when_some(subtitle, |d, sub| {
                    d.child(div().text_xs().text_color(muted).child(sub))
                }),
        )
        .child(
            div()
                .id(id)
                .w(px(40.0))
                .h(px(22.0))
                .p(px(2.0))
                .rounded_full()
                .cursor_pointer()
                .bg(if value { accent } else { fg.opacity(0.20) })
                .flex()
                .items_center()
                .when(value, |d| d.justify_end())
                .child(
                    div()
                        .w(px(18.0))
                        .h(px(18.0))
                        .rounded_full()
                        .bg(gpui::white()),
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    on_toggle(!value, cx);
                })),
        )
}

fn stepper_row(
    id: &'static str,
    title: &'static str,
    display: String,
    fg: Hsla,
    muted: Hsla,
    cx: &mut Context<PreferencesWindow>,
    on_step: impl Fn(i32, &mut gpui::App) + Clone + 'static,
) -> impl IntoElement {
    let on_minus = on_step.clone();
    let on_plus = on_step;
    div()
        .px_4()
        .py_2p5()
        .flex()
        .items_center()
        .justify_between()
        .child(div().text_sm().text_color(fg).child(title))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id((id, 0u64))
                        .w(px(24.0))
                        .h(px(24.0))
                        .rounded_md()
                        .bg(fg.opacity(0.08))
                        .hover(|s| s.bg(fg.opacity(0.16)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .child("−")
                        .on_click(cx.listener(move |_, _, _, cx| on_minus(-1, cx))),
                )
                .child(
                    div()
                        .min_w(px(64.0))
                        .text_center()
                        .text_xs()
                        .text_color(muted)
                        .child(display),
                )
                .child(
                    div()
                        .id((id, 1u64))
                        .w(px(24.0))
                        .h(px(24.0))
                        .rounded_md()
                        .bg(fg.opacity(0.08))
                        .hover(|s| s.bg(fg.opacity(0.16)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .child("+")
                        .on_click(cx.listener(move |_, _, _, cx| on_plus(1, cx))),
                ),
        )
}

fn choice_row<T: Copy + PartialEq + 'static>(
    id: &'static str,
    title: &'static str,
    choices: &[(T, &'static str)],
    current: T,
    fg: Hsla,
    _muted: Hsla,
    accent: Hsla,
    cx: &mut Context<PreferencesWindow>,
    on_pick: impl Fn(T, &mut gpui::App) + Clone + 'static,
) -> impl IntoElement {
    div()
        .px_4()
        .py_2p5()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(div().text_sm().text_color(fg).child(title))
        .child(
            div()
                .flex()
                .gap_1p5()
                .children(choices.iter().enumerate().map(|(idx, (val, label))| {
                    let active = *val == current;
                    let val = *val;
                    let cb = on_pick.clone();
                    div()
                        .id((id, idx as u64))
                        .px_2p5()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .text_xs()
                        .bg(if active { accent } else { fg.opacity(0.08) })
                        .text_color(if active { gpui::white() } else { fg })
                        .child(*label)
                        .on_click(cx.listener(move |_, _, _, cx| cb(val, cx)))
                })),
        )
}

fn render_palette_card(
    palette: &Palette,
    scheme: &PaletteScheme,
    selected: bool,
    fg: Hsla,
    accent: Hsla,
    cx: &mut Context<PreferencesWindow>,
) -> impl IntoElement {
    let id_str = palette.id.clone();
    let display_name: SharedString = palette.display_name.clone().into();
    let bg = scheme.background.to_hsla();
    let text_fg = scheme.foreground.to_hsla();
    let remote = scheme.remote.to_hsla();
    let admin = scheme.admin.to_hsla();
    let c11 = scheme.ansi[10].to_hsla();
    let c13 = scheme.ansi[12].to_hsla();
    let c10 = scheme.ansi[9].to_hsla();
    let c12 = scheme.ansi[11].to_hsla();
    let c15 = scheme.ansi[14].to_hsla();
    let mono = crate::fonts::terminal_font(crate::config::default_monospace_family());

    div()
        .id(SharedString::from(format!("pal-{}", palette.id)))
        .p_1p5()
        .rounded_lg()
        .cursor_pointer()
        .border_2()
        .border_color(if selected { accent } else { fg.opacity(0.10) })
        .hover(|s| s.border_color(accent.opacity(0.6)))
        .flex()
        .flex_col()
        .gap_1p5()
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.global_mut::<AppState>().settings.palette = id_str.clone();
            notify_all_windows_settings(cx);
        }))
        .child(
            div()
                .w_full()
                .h(px(112.0))
                .p_2()
                .rounded_md()
                .bg(bg)
                .flex()
                .flex_col()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .items_center()
                        .gap_1()
                        .child(div().w(px(9.0)).h(px(5.0)).bg(remote))
                        .child(div().w(px(9.0)).h(px(5.0)).mr_1().bg(admin))
                        .children(CustomColor::ALL.iter().map(|c| {
                            let (col, _) = scheme.custom_color(*c);
                            div().w(px(9.0)).h(px(5.0)).bg(col.to_hsla())
                        })),
                )
                .child(
                    div()
                        .font(mono)
                        .text_size(px(10.0))
                        .line_height(px(13.0))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .child(div().text_color(c11).child("user@host"))
                                .child(div().text_color(text_fg).child(":"))
                                .child(div().text_color(c13).child("~"))
                                .child(div().text_color(text_fg).child("$ ls")),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_1()
                                .child(div().text_color(c13).child("Docs"))
                                .child(div().text_color(c11).child("run.sh"))
                                .child(div().text_color(text_fg).child("notes.txt")),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_1p5()
                                .child(div().text_color(c10).child("err"))
                                .child(div().text_color(c12).child("warn"))
                                .child(div().text_color(c15).child("info")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().flex().gap_1().children(
                            (0..8).map(|i| {
                                div().w(px(12.0)).h(px(12.0)).bg(scheme.ansi[i].to_hsla())
                            }),
                        ))
                        .child(div().flex().gap_1().children(
                            (8..16).map(|i| {
                                div().w(px(12.0)).h(px(12.0)).bg(scheme.ansi[i].to_hsla())
                            }),
                        )),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_center()
                .text_color(fg)
                .child(display_name),
        )
}
