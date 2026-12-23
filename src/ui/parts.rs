//! The parts every page is built from: buttons, cards, dialogs, empty states
//! and loading bars. A page describes what it shows; how it looks is decided
//! here once. `gallery` shows them all in light and dark.
use gpui::{
    Div, ElementId, FontWeight, Hsla, InteractiveElement, SharedString, Stateful,
    StatefulInteractiveElement, div, prelude::*, px, transparent_black,
};

use super::{Elevation, elevation, icon};
use crate::theme::{Theme, TypeScale, radius, sp};

/// How much a button asks for attention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The one action that moves the work forward. At most one per context.
    Primary,
    /// An ordinary action beside it.
    Secondary,
    /// A low-frequency row action, so a card never reads as a wall of boxes.
    Ghost,
}

/// The labelled button. Callers attach activation, usually with
/// `ActivationExt::on_activation`, which also answers Enter and Space.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    tone: Tone,
    theme: &Theme,
) -> Stateful<Div> {
    build_button(id.into(), None, label.into(), tone, *theme)
}

/// A button led by an icon in the label's color. With an empty label it is an
/// icon alone and then needs a tooltip.
pub fn icon_label_button(
    id: impl Into<ElementId>,
    path: &'static str,
    label: impl Into<SharedString>,
    tone: Tone,
    theme: &Theme,
) -> Stateful<Div> {
    build_button(id.into(), Some(path), label.into(), tone, *theme)
}

fn build_button(
    id: ElementId,
    leading: Option<&'static str>,
    label: SharedString,
    tone: Tone,
    theme: Theme,
) -> Stateful<Div> {
    let darker = |by: f32| Hsla {
        l: theme.primary.l - by,
        ..theme.primary
    };
    let (hovered, pressed) = (darker(0.05), darker(0.09));
    let leading_color = match tone {
        Tone::Primary => theme.on_primary,
        Tone::Secondary => theme.text,
        Tone::Ghost => theme.text_secondary,
    };
    div()
        .id(id)
        .tab_index(0)
        .tab_stop(true)
        .h(px(32.0))
        .flex_shrink_0()
        .px(px(14.0))
        .rounded_full()
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(7.0))
        .text_body()
        .font_weight(FontWeight::MEDIUM)
        .cursor_default()
        .map(|button| match tone {
            Tone::Primary => button
                .bg(theme.primary)
                .border_color(theme.primary)
                .text_color(theme.on_primary)
                .font_weight(FontWeight::SEMIBOLD)
                .shadow(elevation(&theme, Elevation::Rest))
                .hover(move |style| style.bg(hovered).border_color(hovered))
                .active(move |style| style.bg(pressed).border_color(pressed)),
            Tone::Secondary => button
                .bg(theme.raised)
                .border_color(theme.border_strong)
                .text_color(theme.text)
                .hover(move |style| style.bg(theme.overlay_strong))
                .active(move |style| style.bg(theme.overlay)),
            Tone::Ghost => button
                .border_color(transparent_black())
                .text_color(theme.text_secondary)
                .hover(move |style| style.bg(theme.overlay).text_color(theme.text))
                .active(move |style| style.bg(theme.overlay_strong)),
        })
        .focus_visible(move |style| style.border_1().border_color(theme.accent))
        .when_some(leading, |button, path| {
            button.child(icon(path, 14.0, leading_color))
        })
        // An empty child would add the gap and push a lone icon off-centre.
        .when(!label.is_empty(), |button| button.child(label))
}

/// Card stock: one object resting on a page.
pub fn card(theme: &Theme) -> Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(radius::LARGE)
        .border_1()
        .border_color(theme.ticket_border)
        .bg(theme.ticket)
        .shadow(elevation(theme, Elevation::Rest))
}

/// The surface of a dialog. Callers set its width and content.
pub fn dialog(theme: &Theme) -> Div {
    div()
        .w_full()
        .overflow_hidden()
        .rounded(radius::PANEL)
        .border_1()
        .border_color(theme.border)
        .bg(theme.composer)
        .shadow(elevation(theme, Elevation::Float))
        .flex()
        .flex_col()
}

/// What a page shows before it has anything: what belongs here, and how it
/// gets here. Callers may add one action below.
pub fn empty_state(
    path: &'static str,
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    theme: &Theme,
) -> Div {
    let detail: SharedString = detail.into();
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.0))
        .p(px(40.0))
        .child(
            div()
                .size(px(44.0))
                .rounded(radius::LARGE)
                .bg(theme.overlay)
                .flex()
                .items_center()
                .justify_center()
                .child(icon(path, 21.0, theme.text_tertiary)),
        )
        .child(
            div()
                .text_title()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .text_center()
                .child(title.into()),
        )
        .when(!detail.is_empty(), |state| {
            state.child(
                div()
                    .max_w(px(420.0))
                    .text_body()
                    .line_height(sp(18.0))
                    .text_color(theme.text_secondary)
                    .text_center()
                    .child(detail),
            )
        })
}

/// One bar of a loading placeholder, shaped like the text it stands for. Wrap
/// the whole placeholder in `motion::pulse`, which honors reduced motion.
pub fn loading_bar(width: f32, height: f32, theme: &Theme) -> Div {
    div()
        .h(px(height))
        .w(px(width))
        .flex_none()
        .rounded_full()
        .bg(theme.overlay_strong)
}

/// The key that does the same as the row it sits in.
pub fn shortcut_pill(label: impl Into<SharedString>, enabled: bool, theme: &Theme) -> Div {
    div()
        .h(px(22.0))
        .min_w(px(34.0))
        .px(px(7.0))
        .rounded_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme.overlay_strong)
        .text_body()
        .text_color(if enabled {
            theme.text_secondary
        } else {
            theme.text_ghost
        })
        .child(label.into())
}
