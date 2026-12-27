//! Context menu rendering and builders (hub, session, saved session, skill).

use super::*;

impl TermWindow {
    pub(super) fn render_window_context_menu(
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
            ContextMenuTarget::Hub { .. } => {
                500.0
                    + 26.0
                        * cx.global::<AppState>()
                            .ai_context_config
                            .context_groups
                            .len() as f32
            }
            ContextMenuTarget::Group { .. } => 180.0f32,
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
            ContextMenuTarget::Group { group_id } => {
                self.build_group_context_menu(group_id, border, fg, muted, hover_bg, danger, cx)
            }
        };

        anchored()
            .position(pos)
            .child(
                div()
                    .id("window-context-menu")
                    .w(px(menu_w))
                    .max_h((vp.height - px(16.0)).max(px(120.0)))
                    .overflow_y_scroll()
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
                    .child(div().flex_shrink_0().child(body)),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn context_menu_row(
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
    fn build_group_context_menu(
        &self,
        group_id: &str,
        border: gpui::Hsla,
        fg: gpui::Hsla,
        muted: gpui::Hsla,
        hover_bg: gpui::Hsla,
        danger: gpui::Hsla,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let groups = &cx.global::<AppState>().ai_context_config.context_groups;
        let pos = groups.iter().position(|g| g.id == group_id).unwrap_or(0);
        let can_up = pos > 0;
        let can_down = pos + 1 < groups.len();
        let id_rename = group_id.to_string();
        let id_delete = group_id.to_string();
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .children(
                [
                    (
                        "ctx-menu-group-top",
                        "⇡",
                        tr("Move to Top"),
                        ContextOrderOp::ToTop,
                        can_up,
                    ),
                    (
                        "ctx-menu-group-up",
                        "↑",
                        tr("Move Up"),
                        ContextOrderOp::Up,
                        can_up,
                    ),
                    (
                        "ctx-menu-group-down",
                        "↓",
                        tr("Move Down"),
                        ContextOrderOp::Down,
                        can_down,
                    ),
                    (
                        "ctx-menu-group-bottom",
                        "⇣",
                        tr("Move to Bottom"),
                        ContextOrderOp::ToBottom,
                        can_down,
                    ),
                ]
                .map(|(id, icon, label, op, enabled)| {
                    let group_id = group_id.to_string();
                    Self::context_menu_row(
                        id.into(),
                        format!("{icon} {label}"),
                        None,
                        enabled,
                        false,
                        fg,
                        muted,
                        hover_bg,
                        danger,
                    )
                    .when(enabled, |d| {
                        d.on_click(cx.listener(move |this, _, _, cx| {
                            this.context_menu = None;
                            this.update_context_config(cx, |cfg| cfg.reorder_group(&group_id, op));
                        }))
                    })
                }),
            )
            .child(div().h(px(1.0)).my_1().bg(border))
            .child(
                Self::context_menu_row(
                    "ctx-menu-group-rename".into(),
                    tr("Rename…"),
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
                    this.open_name_prompt(
                        NamePromptKind::RenameGroup(id_rename.clone()),
                        window,
                        cx,
                    );
                })),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-group-delete".into(),
                    tr("Delete Group"),
                    None,
                    true,
                    true,
                    fg,
                    muted,
                    hover_bg,
                    danger,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.context_menu = None;
                    this.update_context_config(cx, |cfg| cfg.delete_group(&id_delete));
                })),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_hub_context_menu(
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
        let all_ids: Vec<String> = self
            .ai_panel
            .catalog
            .contexts
            .iter()
            .map(|c| c.id.clone())
            .collect();
        let siblings = cx
            .global::<AppState>()
            .ai_context_config
            .sibling_ids(&all_ids, context_id);
        let sibling_pos = siblings.iter().position(|id| id == context_id).unwrap_or(0);
        let can_up = sibling_pos > 0;
        let can_down = sibling_pos + 1 < siblings.len();
        let open_count = self
            .tabs
            .iter()
            .filter(|t| t.read(cx).ai_context_id.as_deref() == Some(context_id))
            .count();
        let selected_agent = self.ai_panel.selected_agent;
        let cfg = &cx.global::<AppState>().ai_context_config;
        let has_custom = cfg.context_colors.contains_key(context_id)
            || cfg.context_order.iter().any(|id| id == context_id)
            || cfg.context_aliases.contains_key(context_id);
        let groups: Vec<(String, String)> = cfg
            .context_groups
            .iter()
            .map(|g| (g.id.clone(), g.name.clone()))
            .collect();
        let current_group = cfg
            .context_group_of
            .get(context_id)
            .filter(|gid| groups.iter().any(|(id, _)| id == *gid))
            .cloned();
        let is_folder_root = ctx.is_folder;
        let id_rename = ctx.id.clone();
        let id_hide = ctx.id.clone();
        let id_new_group = ctx.id.clone();
        let id_ungroup = ctx.id.clone();
        let path_remove = ctx.path.clone();
        let group_rows: Vec<_> = groups
            .into_iter()
            .map(|(gid, name)| {
                let context_id = context_id.to_string();
                let label = if current_group.as_deref() == Some(gid.as_str()) {
                    format!("✓ {name}")
                } else {
                    name
                };
                Self::context_menu_row(
                    format!("ctx-menu-hub-group-{gid}").into(),
                    label,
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
                    this.update_context_config(cx, |cfg| {
                        cfg.assign_context_group(&context_id, Some(&gid))
                    });
                }))
            })
            .collect();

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
                    format!("⇡ {}", tr("Move to Top")),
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
                    format!("↑ {}", tr("Move Up")),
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
                    format!("↓ {}", tr("Move Down")),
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
                    "ctx-menu-hub-rename".into(),
                    tr("Rename…"),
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
                    this.open_name_prompt(
                        NamePromptKind::RenameContext(id_rename.clone()),
                        window,
                        cx,
                    );
                })),
            )
            .child(
                Self::context_menu_row(
                    "ctx-menu-hub-hide".into(),
                    tr("Hide"),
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
                    this.hide_context(&id_hide, cx);
                })),
            )
            .child(
                div()
                    .px_2p5()
                    .pt_1()
                    .text_size(px(10.0))
                    .text_color(muted)
                    .child(tr("Move to Group")),
            )
            .children(group_rows)
            .child(
                Self::context_menu_row(
                    "ctx-menu-hub-new-group".into(),
                    tr("New Group…"),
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
                    this.open_name_prompt(
                        NamePromptKind::NewGroup {
                            assign: Some(id_new_group.clone()),
                        },
                        window,
                        cx,
                    );
                })),
            )
            .when(current_group.is_some(), |d| {
                d.child(
                    Self::context_menu_row(
                        "ctx-menu-hub-ungroup".into(),
                        tr("Remove from Group"),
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
                        this.update_context_config(cx, |cfg| {
                            cfg.assign_context_group(&id_ungroup, None)
                        });
                    })),
                )
            })
            .when(is_folder_root, |d| {
                d.child(
                    Self::context_menu_row(
                        "ctx-menu-hub-remove-folder".into(),
                        tr("Remove Folder"),
                        None,
                        true,
                        true,
                        fg,
                        muted,
                        hover_bg,
                        danger,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        this.remove_folder_root(&path_remove, cx);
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
    pub(super) fn build_session_context_menu(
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
        let ctx_id = tab.ai_context_id.clone().filter(|c| !c.trim().is_empty());
        let current_subtopic = tab.subtopic.clone();
        let hub_subtopics = match ctx_id.as_deref() {
            Some(cid) => cx
                .global::<AppState>()
                .workspace_sessions
                .subtopics_for_context(cid),
            None if pinned => cx
                .global::<AppState>()
                .workspace_sessions
                .all_pinned_subtopics(),
            None => Vec::new(),
        };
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
                !hub_subtopics.is_empty() || current_subtopic.is_some(),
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
    pub(super) fn build_saved_session_context_menu(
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
        let ctx_id = (!rec.context_id.trim().is_empty()).then_some(rec.context_id.as_str());
        let hub_subtopics = match ctx_id {
            Some(cid) => cx
                .global::<AppState>()
                .workspace_sessions
                .subtopics_for_context(cid),
            None if rec.pinned => cx
                .global::<AppState>()
                .workspace_sessions
                .all_pinned_subtopics(),
            None => Vec::new(),
        };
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
    pub(super) fn build_skill_context_menu(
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
