//! Every shared part in light and dark, side by side. Development builds open
//! it with `ION_DESIGN_GALLERY=1`; it holds no data and performs no work.
use gpui::{
    AnyElement, App, Context, Div, FontWeight, Hsla, InteractiveElement, Render,
    StatefulInteractiveElement, TitlebarOptions, Window, WindowOptions, div, prelude::*, px, size,
};

use super::mascot::{Mascot, Mood, Shape};
use super::parts::{
    Tone, button, card, dialog, empty_state, icon_label_button, loading_bar, shortcut_pill,
};
use super::{Elevation, elevation, icon_button, segment, segmented_track, status_pill};
use crate::theme::{Theme, TypeScale, radius};

struct Gallery;

pub fn open(cx: &mut App) -> anyhow::Result<()> {
    cx.open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("Ion design system".into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(900.0), px(600.0))),
            ..Default::default()
        },
        |_, cx| cx.new(|_| Gallery),
    )?;
    Ok(())
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .child(column("light", Theme::light()))
            .child(column("dark", Theme::dark()))
    }
}

fn section(title: &'static str, theme: &Theme) -> Div {
    div().flex().flex_col().gap(px(10.0)).child(
        div()
            .text_meta()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text_tertiary)
            .child(title),
    )
}

fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.0))
}

fn column(name: &'static str, theme: Theme) -> AnyElement {
    let swatch = |label: &'static str, color: Hsla| {
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .size(px(44.0))
                    .rounded(radius::MEDIUM)
                    .border_1()
                    .border_color(theme.border)
                    .bg(color),
            )
            .child(
                div()
                    .text_meta()
                    .text_color(theme.text_secondary)
                    .child(label),
            )
    };
    let corner = |label: &'static str, corner: gpui::Pixels| {
        div()
            .size(px(64.0))
            .rounded(corner)
            .bg(theme.raised)
            .border_1()
            .border_color(theme.border_strong)
            .flex()
            .items_center()
            .justify_center()
            .text_meta()
            .text_color(theme.text_secondary)
            .child(label)
    };
    let level = |label: &'static str, level: Elevation| {
        div()
            .w(px(96.0))
            .h(px(56.0))
            .rounded(radius::LARGE)
            .bg(theme.raised)
            .shadow(elevation(&theme, level))
            .flex()
            .items_center()
            .justify_center()
            .text_meta()
            .text_color(theme.text_secondary)
            .child(label)
    };
    let id = |part: &str| gpui::SharedString::from(format!("gallery-{name}-{part}"));
    div()
        .id(id("column"))
        .flex_1()
        .h_full()
        .overflow_y_scroll()
        .bg(theme.canvas)
        .text_color(theme.text)
        .p(px(28.0))
        .flex()
        .flex_col()
        .gap(px(24.0))
        .child(
            section("Type", &theme)
                .child(div().text_display().child("Display 28"))
                .child(div().text_page().child("Page 20"))
                .child(div().text_heading().child("Heading 16"))
                .child(div().text_title().child("Title 14"))
                .child(div().text_body().child("Body 13, for controls and rows"))
                .child(
                    div()
                        .text_meta()
                        .child("Meta 11.5, for ages, counts and states"),
                ),
        )
        .child(
            section("Color", &theme).child(
                row()
                    .child(swatch("primary", theme.primary))
                    .child(swatch("accent", theme.accent))
                    .child(swatch("canvas", theme.canvas))
                    .child(swatch("raised", theme.raised))
                    .child(swatch("inset", theme.inset))
                    .child(swatch("success", theme.success))
                    .child(swatch("warning", theme.warning))
                    .child(swatch("danger", theme.danger)),
            ),
        )
        .child(
            section("Corners", &theme).child(
                row()
                    .child(corner("mark 4", radius::MARK))
                    .child(corner("small 6", radius::SMALL))
                    .child(corner("medium 8", radius::MEDIUM))
                    .child(corner("large 12", radius::LARGE))
                    .child(corner("panel 16", radius::PANEL)),
            ),
        )
        .child(
            section("Height", &theme).child(
                row()
                    .gap(px(20.0))
                    .child(level("rest", Elevation::Rest))
                    .child(level("lifted", Elevation::Lifted))
                    .child(level("float", Elevation::Float)),
            ),
        )
        .child(
            section("Buttons", &theme).child(
                row()
                    .child(button(id("primary"), "Run it", Tone::Primary, &theme))
                    .child(button(id("secondary"), "Edit", Tone::Secondary, &theme))
                    .child(button(id("ghost"), "Not now", Tone::Ghost, &theme))
                    .child(icon_label_button(
                        id("icon"),
                        "icons/plus.svg",
                        "New task",
                        Tone::Secondary,
                        &theme,
                    ))
                    .child(button(id("off"), "Unavailable", Tone::Secondary, &theme).opacity(0.5))
                    .child(icon_button(id("tool"), "icons/copy.svg", theme)),
            ),
        )
        .child(
            section("States and choices", &theme).child(
                row()
                    .child(status_pill(
                        "icons/check.svg",
                        "Ready",
                        theme.success,
                        theme.overlay,
                    ))
                    .child(status_pill(
                        "icons/alert.svg",
                        "Failed",
                        theme.danger,
                        theme.danger_soft,
                    ))
                    .child(shortcut_pill("Enter", true, &theme))
                    .child(
                        segmented_track(&theme)
                            .child(segment(id("one"), "Board", true, &theme))
                            .child(segment(id("two"), "List", false, &theme)),
                    ),
            ),
        )
        .child(
            section("Card", &theme).child(
                card(&theme)
                    .p(px(16.0))
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_title()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Sign in with a passkey"),
                    )
                    .child(
                        div()
                            .text_body()
                            .text_color(theme.text_secondary)
                            .child("Two checks passed. One question needs you."),
                    ),
            ),
        )
        .child(
            section("Dialog", &theme).child(
                dialog(&theme)
                    .max_w(px(420.0))
                    .p(px(20.0))
                    .gap(px(14.0))
                    .child(
                        div()
                            .text_heading()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Commit changes"),
                    )
                    .child(
                        div()
                            .text_body()
                            .text_color(theme.text_secondary)
                            .child("4 files will be saved to this branch."),
                    )
                    .child(
                        row()
                            .justify_end()
                            .child(button(id("cancel"), "Cancel", Tone::Ghost, &theme))
                            .child(button(id("commit"), "Commit", Tone::Primary, &theme)),
                    ),
            ),
        )
        .child(
            section("Characters", &theme).children(Shape::ALL.map(|shape| {
                row().children(Mood::ALL.map(|mood| {
                    Mascot::new(
                        gpui::SharedString::from(format!("{name}-{shape:?}-{mood:?}")),
                        shape,
                        mood,
                        48.0,
                    )
                }))
            })),
        )
        .child(
            section("Loading", &theme).child(
                card(&theme)
                    .p(px(16.0))
                    .gap(px(10.0))
                    .child(loading_bar(180.0, 12.0, &theme))
                    .child(loading_bar(260.0, 9.0, &theme))
                    .child(loading_bar(120.0, 9.0, &theme)),
            ),
        )
        .child(
            section("Nothing here yet", &theme).child(card(&theme).child(empty_state(
                "icons/file.svg",
                "No assets yet",
                "Images, pages and documents your agents make appear here.",
                &theme,
            ))),
        )
        .into_any_element()
}
