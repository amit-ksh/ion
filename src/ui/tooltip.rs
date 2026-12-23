//! Waku's tooltip surface.
//!
//! GPUI already owns tooltip *behaviour* — hover timing, placement, dismissal —
//! through `InteractiveElement::tooltip`, which asks only for a view to render.
//! This is that view, and nothing more.

use gpui::{
    AnyView, App, AppContext, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, px,
};

use crate::theme::{Theme, TypeScale, radius, sp};

/// A single-line hint.
pub struct Tooltip {
    label: SharedString,
}

impl Tooltip {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
        }
    }

    /// Build the view GPUI's `.tooltip(..)` expects. While a menu is open the
    /// hint renders empty so it cannot cover the menu.
    pub fn build(self, _window: &mut Window, cx: &mut App) -> AnyView {
        if super::menu::any_menu_open() {
            return cx.new(|_| Hidden).into();
        }
        cx.new(|_| self).into()
    }

    /// Shorthand for the overwhelmingly common case:
    /// `.tooltip(Tooltip::text("Copy message"))`.
    pub fn text(
        label: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let label = label.into();
        move |window, cx| Tooltip::new(label.clone()).build(window, cx)
    }
}

struct Hidden;

impl Render for Hidden {
    fn render(&mut self, _window: &mut Window, _cx: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        // The outer wrapper is transparent and only offsets the card from the
        // cursor; the shadow needs a parent that does not clip it.
        div().pt(px(4.0)).pl(px(2.0)).child(
            div()
                .px(px(8.0))
                .py(px(5.0))
                .rounded(radius::MEDIUM)
                .border_1()
                .border_color(theme.border)
                .bg(theme.raised)
                .shadow(super::elevation(&theme, super::Elevation::Float))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_body()
                .line_height(sp(15.0))
                .text_color(theme.text_secondary)
                .child(self.label.clone()),
        )
    }
}
