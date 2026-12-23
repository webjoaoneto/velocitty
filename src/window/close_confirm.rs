//! Close confirmation dialog render.

use super::*;

impl TermWindow {
    pub(super) fn render_close_confirm(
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

}
