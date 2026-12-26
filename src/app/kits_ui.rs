//! Kits on Home: pick a kind of work and a job, and the message box is filled
//! with a request that already says how to do it well. Everything sent can be
//! read and changed first.
use std::ops::Range;

use super::*;
use waku_client::kits::{KitEntry, KitJob};

#[derive(Default)]
pub(super) struct KitsUi {
    entries: Rc<Vec<KitEntry>>,
    /// The project the entries were read for.
    project: Option<Uuid>,
    loading: bool,
    /// The last request put in the message box, so choosing another job
    /// replaces it instead of piling up.
    filled: Option<String>,
}

fn kit_icon(name: &str) -> &'static str {
    match name {
        "Build" => "icons/terminal.svg",
        "Design" => "icons/image.svg",
        "Video" => "icons/video.svg",
        "Marketing" => "icons/megaphone.svg",
        "Launch" => "icons/rocket.svg",
        "Automate" => "icons/rotate-cw.svg",
        "Track" => "icons/chart-column.svg",
        _ => "icons/package.svg",
    }
}

/// The first thing only the user knows, in [square brackets].
fn first_gap(text: &str) -> Option<Range<usize>> {
    let start = text.find('[')?;
    let end = start + text[start..].find(']')?;
    Some(start..end + 1)
}

/// What the message box holds after a job is chosen. Words of the user's own
/// are kept and come first.
fn filled_with(current: &str, previous: Option<&str>, request: &str) -> String {
    let own = previous
        .and_then(|previous| current.trim_end().strip_suffix(previous))
        .unwrap_or(current)
        .trim();
    if own.is_empty() {
        request.to_owned()
    } else {
        format!("{own}\n\n{request}")
    }
}

impl Waku {
    /// Read the kits of the project in use, unless they are already here.
    pub(super) fn refresh_kits(&mut self, cx: &mut Context<Self>) {
        let project = self
            .selected_project()
            .filter(|project| !project.is_projectless())
            .map(|project| project.id);
        if self.kits.loading || (self.kits.project == project && !self.kits.entries.is_empty()) {
            return;
        }
        self.kits.loading = true;
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    client.request(
                        Uuid::nil(),
                        Uuid::nil(),
                        waku_client::Command::ListKits {
                            project_id: project,
                        },
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.kits.loading = false;
                // Without them Home simply has no row; it is not worth an error.
                if let Ok(waku_client::ResponsePayload::Kits { kits }) = result {
                    this.kits.entries = Rc::new(kits);
                    this.kits.project = project;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn start_job(
        &mut self,
        entry: &KitEntry,
        job: &KitJob,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fill_request(entry.message(job, self.kits_system()), window, cx);
    }

    /// The commands offered are for the computer the work happens on.
    fn kits_system(&self) -> &'static str {
        match &self.remote {
            Some(remote) => match remote.machine.system.as_str() {
                "Darwin" => "macos",
                "Windows" => "windows",
                _ => "linux",
            },
            None => std::env::consts::OS,
        }
    }

    fn fill_request(&mut self, request: String, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.composer.read(cx).content(cx).to_owned();
        let text = filled_with(&current, self.kits.filled.as_deref(), &request);
        let gap = first_gap(&request).map(|gap| {
            let before = text.len() - request.len();
            before + gap.start..before + gap.end
        });
        self.kits.filled = Some(request);
        self.composer.update(cx, |composer, cx| {
            composer.set_content(text, cx);
            if let Some(gap) = gap {
                composer.select_range(gap, cx);
            }
        });
        self.schedule_composer_draft_save(cx);
        let focus = self.composer_focus(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// One quiet row under the message box: a kind of work, then a job.
    pub(super) fn render_kits(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.kits.entries.is_empty() {
            return None;
        }
        let theme = Theme::current(cx);
        let entries = self.kits.entries.clone();
        let chips = entries
            .iter()
            .enumerate()
            .map(|(index, entry)| self.render_kit(index, entry, &theme, cx))
            .collect::<Vec<_>>();
        Some(
            div()
                .id("kits")
                .w_full()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(5.0))
                .child(
                    self.kit_chip(
                        "whole-product",
                        "icons/users.svg",
                        Some(tr!("kits.product").into()),
                        &theme,
                    )
                    .border_color(theme.accent.opacity(0.5))
                    .tooltip(Tooltip::text(tr!("kits.product_hint")))
                    .on_activation(cx, |this, _, cx| this.start_product(cx)),
                )
                .children(chips)
                .child(
                    self.kit_chip("new-kit", "icons/plus.svg", None, &theme)
                        .tooltip(Tooltip::text(format!(
                            "{}: {}",
                            tr!("kits.new"),
                            tr!("kits.new_hint")
                        )))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.fill_request(tr!("kits.new_request"), window, cx)
                        }))
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                this.fill_request(tr!("kits.new_request"), window, cx);
                                cx.stop_propagation();
                            }
                        })),
                )
                .into_any_element(),
        )
    }

    /// Hand a whole product to the agency. What is written here already becomes
    /// the idea.
    fn start_product(&mut self, cx: &mut Context<Self>) {
        let idea = self.composer.read(cx).content(cx).to_owned();
        self.propose_product(idea, cx);
    }

    fn kit_chip(
        &self,
        id: impl Into<gpui::ElementId>,
        path: &'static str,
        label: Option<SharedString>,
        theme: &Theme,
    ) -> Stateful<Div> {
        let (hover, accent) = (theme.overlay, theme.accent);
        div()
            .id(id)
            .tab_index(0)
            .h(px(28.0))
            .px(px(9.0))
            .rounded_full()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface.opacity(0.6))
            .flex()
            .items_center()
            .gap(px(5.0))
            .cursor_default()
            .text_body()
            .text_color(theme.text_secondary)
            .hover(move |style| style.bg(hover))
            .focus_visible(move |style| style.border_color(accent))
            .child(icon(path, 12.0, theme.text_tertiary))
            .children(label)
    }

    fn render_kit(
        &self,
        index: usize,
        entry: &KitEntry,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = SharedString::from(entry.kit.name.clone());
        let chip = self.kit_chip(
            SharedString::from(format!("kit-{index}")),
            if entry.error.is_some() {
                "icons/alert.svg"
            } else {
                kit_icon(&entry.kit.name)
            },
            Some(name),
            theme,
        );
        if let Some(error) = &entry.error {
            return chip
                .tooltip(Tooltip::text(error.clone()))
                .into_any_element();
        }
        let chip = chip.when(!entry.kit.about.is_empty(), |chip| {
            chip.tooltip(Tooltip::text(entry.kit.about.clone()))
        });
        let handle = self.menu_handle(format!("kit-{index}"), cx);
        let weak = cx.entity().downgrade();
        let entries = self.kits.entries.clone();
        dropdown_menu(
            chip,
            SharedString::from(format!("kit-menu-{index}")),
            &handle,
            MenuAlign::BelowLeft,
            move |_| {
                let Some(entry) = entries.get(index) else {
                    return Vec::new();
                };
                entry
                    .kit
                    .jobs
                    .iter()
                    .enumerate()
                    .map(|(job, choice)| {
                        let (weak, entries) = (weak.clone(), entries.clone());
                        MenuItem::new(choice.title.clone(), move |window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                let entry = &entries[index];
                                this.start_job(entry, &entry.kit.jobs[job], window, cx);
                            });
                        })
                    })
                    .collect()
            },
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_another_job_replaces_the_last_one_and_keeps_your_words() {
        assert_eq!(filled_with("", None, "Cut [file]"), "Cut [file]");
        assert_eq!(
            filled_with("Cut [file]", Some("Cut [file]"), "Trim"),
            "Trim"
        );
        let both = filled_with("For the demo day", None, "Cut [file]");
        assert_eq!(both, "For the demo day\n\nCut [file]");
        assert_eq!(
            filled_with(&both, Some("Cut [file]"), "Trim"),
            "For the demo day\n\nTrim"
        );
        // Edited since: it is the user's text now and stays.
        assert_eq!(
            filled_with("Cut intro.mp4", Some("Cut [file]"), "Trim"),
            "Cut intro.mp4\n\nTrim"
        );
    }

    #[test]
    fn the_first_gap_is_what_gets_selected() {
        assert_eq!(first_gap("Cut [file] to [length]"), Some(4..10));
        assert_eq!(first_gap("Nothing to fill in"), None);
    }
}
