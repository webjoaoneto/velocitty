//! Render of the overview grid and the custom tabs page.

use super::*;

impl TermWindow {
    pub(super) fn render_overview(&self, cx: &mut Context<Self>) -> impl IntoElement {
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

    pub(super) fn render_custom_tabs_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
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

}
