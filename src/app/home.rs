use super::*;
use crate::ui::parts::{Tone, button};
use gpui::{PathBuilder, relative};

/// The tear line between a ticket's stub and its body.
pub(super) fn perforation(color: Hsla) -> impl IntoElement {
    div().mx(px(12.0)).h(px(1.0)).child(
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let y = bounds.origin.y + px(0.5);
                let mut builder = PathBuilder::stroke(px(1.0)).dash_array(&[px(3.0), px(3.0)]);
                builder.move_to(point(bounds.origin.x, y));
                builder.line_to(point(bounds.origin.x + bounds.size.width, y));
                if let Ok(line) = builder.build() {
                    window.paint_path(line, color);
                }
            },
        )
        .size_full(),
    )
}

/// The home glow field: one mint-to-lime wash rising from the bottom edge.
/// Both layers fade vertically to zero alpha at their top edge; GPUI
/// gradients have two stops and no mask, so a diagonal layer would end on a
/// visible seam. Place it first inside a `relative()` container.
pub(super) fn glow_field(theme: &Theme) -> [Div; 2] {
    let clear_mint = Hsla {
        a: 0.0,
        ..theme.glow_mint
    };
    let clear_lime = Hsla {
        a: 0.0,
        ..theme.glow_lime
    };
    [
        div()
            .absolute()
            .left_0()
            .bottom_0()
            .w_full()
            .h(relative(0.62))
            .bg(linear_gradient(
                180.0,
                linear_color_stop(clear_mint, 0.0),
                linear_color_stop(theme.glow_mint, 1.0),
            )),
        div()
            .absolute()
            .left_0()
            .bottom_0()
            .w_full()
            .h(relative(0.30))
            .bg(linear_gradient(
                180.0,
                linear_color_stop(clear_lime, 0.0),
                linear_color_stop(theme.glow_lime, 1.0),
            )),
    ]
}

impl Waku {
    /// Home: the question, the message box under it, and what to pick up
    /// again, over one mint-to-lime glow rising from the bottom edge.
    pub(super) fn render_home(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::current(cx);
        let headline = self.render_home_headline(cx);
        let queued = self.render_queued_messages(cx);
        let composer = self.render_composer(window, cx);
        let footer = self.render_workspace_footer(cx);
        let work = self.render_continue_list(cx);
        let nothing_yet = work.is_none();
        let work = work.unwrap_or_else(|| self.render_home_starts(cx));
        let usage = self.render_home_usage(cx);
        let kits = self.render_kits(cx);

        div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .children(glow_field(&theme))
            .child(
                div()
                    .id("home-scroll")
                    .absolute()
                    .inset_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().flex_none().w_full().h(relative(0.10)).min_h(px(20.0)))
                    .child(
                        div()
                            .px(px(24.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(14.0))
                            .children(self.render_chosen_character(cx))
                            .child(headline),
                    )
                    .child(div().h(px(26.0)).flex_none())
                    .child(div().w_full().children(queued))
                    .child(div().w_full().child(composer))
                    .child(div().w_full().child(footer))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(CONTENT_MAX_WIDTH + 40.0))
                            .px(px(20.0))
                            .pt(px(14.0))
                            // A second row must push the list down, not cover it.
                            .flex_none()
                            .children(kits),
                    )
                    .child(div().h(px(34.0)).flex_none())
                    .child(
                        // The same column as the message box, so the page
                        // reads as one line from question to work.
                        div()
                            .w_full()
                            .max_w(px(CONTENT_MAX_WIDTH + 40.0))
                            .px(px(20.0))
                            .flex()
                            .flex_col()
                            .gap(px(26.0))
                            .when(nothing_yet, |column| {
                                column.child(
                                    div()
                                        .px(px(4.0))
                                        .text_body()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text)
                                        .child(tr!("home.start_title")),
                                )
                            })
                            .child(work)
                            .children(usage),
                    )
                    .child(div().h(px(40.0)).flex_none()),
            )
            .into_any_element()
    }

    /// Answer a pending permission where it is listed. The harness's first
    /// allow option leads; its first deny option sends the work back.
    pub(super) fn render_ticket_pass(
        &self,
        session_id: Uuid,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let permission = self
            .runtimes
            .get(&session_id)?
            .pending_permission
            .as_ref()?;
        let allow = permission.options.iter().find(|option| option.allow)?;
        let deny = permission.options.iter().find(|option| !option.allow);
        let answer = |id: &str, label: &str, tone: Tone, option: &str| {
            let (request, option) = (permission.request_id.clone(), option.to_owned());
            button(
                SharedString::from(format!("{id}-{session_id}")),
                SharedString::from(label.to_owned()),
                tone,
                theme,
            )
            .h(px(28.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener({
                let (request, option) = (request.clone(), option.clone());
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.respond_permission_for(session_id, request.clone(), option.clone(), cx);
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    this.respond_permission_for(session_id, request.clone(), option.clone(), cx);
                }
            }))
        };
        Some(
            div()
                .pt(px(6.0))
                .flex()
                .gap(px(8.0))
                .child(answer("task-allow", &allow.label, Tone::Primary, &allow.id))
                .children(
                    deny.map(|deny| answer("task-deny", &deny.label, Tone::Secondary, &deny.id)),
                ),
        )
    }
}
