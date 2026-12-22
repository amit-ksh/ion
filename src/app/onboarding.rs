//! Skippable first-launch setup. Credential access stays on existing workers.
use super::settings::{CredentialAction, GatewayAction};
use super::*;
use crate::credentials::{CredentialKind as Kind, CredentialStatus};
use waku_client::onboarding::{Progress, Step};

pub(super) struct OnboardingUi {
    pub open: bool,
    step: Step,
    focus: FocusHandle,
    indicator_focus: FocusHandle,
    scroll: ScrollHandle,
    personal_nebius: bool,
    personal_gateway: bool,
    pub(super) saved_nebius_project: Option<crate::credentials::nebius_project::ProjectSummary>,
    pub(super) failed_tests: HashSet<Kind>,
}
impl OnboardingUi {
    pub fn new(open: bool, step: Step, cx: &mut App) -> Self {
        Self {
            open,
            step,
            focus: cx.focus_handle(),
            indicator_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            personal_nebius: false,
            personal_gateway: false,
            saved_nebius_project: None,
            failed_tests: HashSet::new(),
        }
    }
}
fn connection(step: Step) -> Option<Kind> {
    match step {
        Step::Welcome => None,
        // Agents bring their own sign-in; a Nebius key is an optional extra.
        Step::Models => None,
        Step::Apps => Some(Kind::ComposioScopedProjectKey),
        Step::Speech => None,
        Step::Gateway => Some(Kind::GatewayPairingToken),
    }
}
fn title(step: Step) -> &'static str {
    match step {
        Step::Welcome => "Welcome to Ion",
        Step::Models => "Coding agents",
        Step::Apps => "Connected apps",
        Step::Speech => "Speech",
        Step::Gateway => "Remote access",
    }
}
fn index(step: Step) -> usize {
    match step {
        Step::Welcome => 0,
        Step::Models => 1,
        Step::Apps => 2,
        Step::Speech => 3,
        Step::Gateway => 4,
    }
}
fn step_icon(step: Step) -> &'static str {
    match step {
        Step::Welcome => "icons/ion.svg",
        Step::Models => "icons/bot.svg",
        Step::Apps => "icons/package.svg",
        Step::Speech => "icons/mic.svg",
        Step::Gateway => "icons/server.svg",
    }
}
impl Waku {
    pub(super) fn initialize_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.onboarding_ui.open {
            self.state
                .set_onboarding_progress(Progress::new(self.onboarding_ui.step));
            self.save();
            self.onboarding_ui.focus.focus(window, cx);
        }
        // One bounded vault snapshot; frames only read these four cached states.
        self.refresh_credential_statuses(cx);
    }
    fn setup_needs_attention(&self, step: Step) -> bool {
        if step == Step::Models {
            return self.model_picker_has_no_providers();
        }
        // Apps, speech and remote access are extras. They ask for attention
        // only when a connection the user set up has stopped working.
        connection(step).is_some_and(|kind| self.onboarding_ui.failed_tests.contains(&kind))
    }
    fn setup_pending_count(&self) -> usize {
        Step::ALL
            .iter()
            .copied()
            .filter(|step| self.setup_needs_attention(*step))
            .count()
    }
    fn setup_status(&self, kind: Kind) -> &'static str {
        if self.credential_busy.contains(&kind) {
            return "Updating connection…";
        }
        if self.onboarding_ui.failed_tests.contains(&kind) {
            return "Test failed · update the details and retry";
        }
        match self.credential_statuses.get(&kind) {
            None => "Checking saved details…",
            Some(CredentialStatus::Missing) if kind == Kind::GatewayPairingToken => {
                "No personal gateway paired"
            }
            Some(CredentialStatus::Missing) if kind == Kind::NebiusSandboxProject => {
                "No AI project saved for this account and key"
            }
            Some(CredentialStatus::Missing) => "No personal key saved",
            Some(CredentialStatus::StoredInVault) => "Saved in OS vault",
            Some(CredentialStatus::ManagedFile) => "Configured by your service file",
            Some(CredentialStatus::MemoryOnly) => "Session only · OS vault needed for tasks",
        }
    }
    pub(super) fn open_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let step = Step::ALL
            .iter()
            .copied()
            .find(|step| self.setup_needs_attention(*step))
            .unwrap_or(Step::Welcome);
        self.settings_page = None;
        self.close_command_palette(window, cx);
        self.onboarding_ui.open = true;
        self.set_setup_step(step, window, cx);
        self.refresh_credential_statuses(cx);
    }
    fn set_setup_step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        for (kind, input) in &self.credential_inputs {
            input.update(cx, |input, cx| {
                input.set_secure(*kind != Kind::NebiusSandboxProject, cx)
            });
        }
        self.gateway_invite_input
            .update(cx, |input, cx| input.set_secure(true, cx));
        self.onboarding_ui.step = step;
        self.onboarding_ui.scroll.set_offset(gpui::Point::default());
        self.state.set_onboarding_progress(Progress::new(step));
        self.save();
        self.onboarding_ui.focus.focus(window, cx);
        if step == Step::Speech {
            self.refresh_speech_runtime_status(cx);
        }
        cx.notify();
    }
    fn leave_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.onboarding_ui.open = false;
        self.state
            .set_onboarding_progress(Progress::new(self.onboarding_ui.step).with_dismissed(true));
        // Unsaved secrets never survive skipping the form in a hidden input.
        for (kind, input) in &self.credential_inputs {
            input.update(cx, |input, cx| {
                input.clear(cx);
                input.set_secure(*kind != Kind::NebiusSandboxProject, cx);
            });
        }
        self.gateway_invite_input.update(cx, |input, cx| {
            input.clear(cx);
            input.set_secure(true, cx);
        });
        self.save();
        if self.setup_pending_count() > 0 {
            self.onboarding_ui.indicator_focus.focus(window, cx);
        } else {
            self.composer.read(cx).focus().focus(window, cx);
        }
        cx.notify();
    }
    fn skip_setup_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(kind) = connection(self.onboarding_ui.step)
            && let Some(input) = self.credential_inputs.get(&kind)
        {
            input.update(cx, |input, cx| input.clear(cx));
        }
        if self.onboarding_ui.step == Step::Models {
            self.credential_inputs[&Kind::NebiusTokenFactoryApiKey]
                .update(cx, |input, cx| input.clear(cx));
        }
        if self.onboarding_ui.step == Step::Gateway {
            self.gateway_invite_input
                .update(cx, |input, cx| input.clear(cx));
        }
        self.next_setup_step(window, cx);
    }
    fn next_setup_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.onboarding_ui.step.next() {
            Some(step) => self.set_setup_step(step, window, cx),
            None => self.leave_setup(window, cx),
        }
    }
    fn setup_settings(&mut self, page: SettingsPage, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_setup(window, cx);
        self.open_settings_page(page, cx);
    }
    fn setup_apps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_setup(window, cx);
        self.open_workspace_page(workspace_control::Page::Apps, cx);
    }
    pub(super) fn render_setup_indicator(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.onboarding_ui.open {
            return None;
        }
        let pending = self.setup_pending_count();
        if pending == 0 {
            return None;
        }
        let theme = Theme::current(cx);
        let checking = Step::ALL
            .into_iter()
            .filter_map(connection)
            .any(|kind| !self.credential_statuses.contains_key(&kind));
        let label = if checking {
            "Finish setup".to_owned()
        } else {
            format!("Finish setup · {pending}")
        };
        Some(
            div()
                .id("ion-setup-indicator")
                .track_focus(&self.onboarding_ui.indicator_focus)
                .tab_index(0)
                .tab_stop(true)
                .h(px(28.0))
                .flex_none()
                .px(px(10.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(sp(12.5))
                .text_color(theme.text)
                .bg(theme.overlay)
                .hover(|s| s.bg(theme.overlay_strong))
                .focus_visible(|s| s.border_1().border_color(theme.accent))
                .child(icon("icons/settings.svg", 15.0, theme.accent))
                .child(label)
                .tooltip(Tooltip::text(
                    "Add missing connection details. Every setup step is optional.",
                ))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| this.open_onboarding(window, cx)))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if !event.keystroke.modifiers.modified()
                        && matches!(event.keystroke.key.as_str(), "enter" | "space")
                    {
                        this.open_onboarding(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .into_any_element(),
        )
    }
    pub(super) fn render_setup_launcher(&self, cx: &mut Context<Self>) -> AnyElement {
        self.control_button("open-ion-setup", "Open setup", cx, |this, window, cx| {
            this.open_onboarding(window, cx)
        })
        .into_any_element()
    }
    pub(super) fn clear_onboarding_account_state(&mut self, cx: &mut Context<Self>) {
        self.invalidate_personal_nebius_project();
        // Account changes cannot leave another account's unsaved setup visible,
        // including a key that was temporarily revealed in this window.
        for (kind, input) in &self.credential_inputs {
            input.update(cx, |input, cx| {
                input.clear(cx);
                input.set_secure(*kind != Kind::NebiusSandboxProject, cx);
            });
        }
        self.gateway_invite_input.update(cx, |input, cx| {
            input.clear(cx);
            input.set_secure(true, cx);
        });
        self.onboarding_ui.personal_nebius = false;
        self.onboarding_ui.personal_gateway = false;
    }

    pub(super) fn invalidate_personal_nebius_project(&mut self) {
        let kind = Kind::NebiusSandboxProject;
        self.onboarding_ui.saved_nebius_project = None;
        self.onboarding_ui.failed_tests.remove(&kind);
        self.credential_statuses.remove(&kind);
        self.credential_feedback.remove(&kind);
        self.credential_busy.remove(&kind);
        let generation = self.credential_generation.entry(kind).or_default();
        *generation = generation.wrapping_add(1);
    }

    pub(super) fn setup_personal_project(&self, cx: &mut Context<Self>) -> Div {
        let theme = Theme::current(cx);
        let kind = Kind::NebiusSandboxProject;
        let saved = self
            .onboarding_ui
            .saved_nebius_project
            .as_ref()
            .filter(|p| Some(&p.workspace_id) == self.cloud_ui.status.workspace_id.as_ref());
        let mut form = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .pt(px(12.0))
            .child(self.setup_field(
                "Sandbox access check · AI project (optional)",
                "setup-personal-nebius-project",
                self.credential_inputs[&kind].clone(),
                "icons/server.svg",
                cx,
            ));
        let mut actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(self.credential_button(kind, CredentialAction::Set, "Save project", cx));
        if let Some(saved) = saved {
            form = form.child(
                div()
                    .text_size(sp(12.5))
                    .text_color(theme.text_secondary)
                    .child(format!("Saved: {}", saved.project_id)),
            );
            actions = actions
                .child(self.credential_button(kind, CredentialAction::Test, "Check access", cx))
                .child(self.credential_button(
                    kind,
                    CredentialAction::Delete,
                    "Remove project",
                    cx,
                ));
        }
        form = form.child(actions).child(
            div()
                .text_size(sp(12.5))
                .text_color(theme.text_secondary)
                .child("Checks beta access only. Execution needs a reviewed worker and budget."),
        );
        if let Some(feedback) = self.credential_feedback.get(&kind) {
            form = form.child(
                div()
                    .text_size(sp(13.0))
                    .text_color(theme.text_secondary)
                    .child(feedback.clone()),
            );
        }
        form
    }

    fn setup_credential_form(
        &self,
        kind: Kind,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = Theme::current(cx);
        let input = self.credential_inputs[&kind].clone();
        let hidden = input.read(cx).is_secure();
        let reveal = input.clone();
        let mut actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(self.credential_button(kind, CredentialAction::Set, "Save key", cx));
        if matches!(
            self.credential_statuses.get(&kind),
            Some(
                CredentialStatus::StoredInVault
                    | CredentialStatus::MemoryOnly
                    | CredentialStatus::ManagedFile
            )
        ) {
            actions = actions.child(self.credential_button(
                kind,
                CredentialAction::Test,
                "Test connection",
                cx,
            ));
        }
        let mut form = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(sp(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        TextField::new(
                            SharedString::from(format!("setup-credential-{}", kind.account())),
                            input,
                        )
                        .comfortable()
                        .icon("icons/lock.svg", 16.0)
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(
                        self.control_button(
                            format!("setup-reveal-{}", kind.account()),
                            if hidden { "Show key" } else { "Hide key" },
                            cx,
                            move |_, _, cx| {
                                reveal.update(cx, |input, cx| {
                                    let hidden = input.is_secure();
                                    input.set_secure(!hidden, cx);
                                });
                                cx.notify();
                            },
                        )
                        .h(px(42.0))
                        .child(icon(
                            if hidden {
                                "icons/eye.svg"
                            } else {
                                "icons/eye-off.svg"
                            },
                            16.0,
                            theme.text_secondary,
                        )),
                    ),
            )
            .child(actions)
            .child(
                div()
                    .text_size(sp(13.0))
                    .text_color(theme.text_secondary)
                    .child(self.setup_status(kind)),
            );
        if let Some(feedback) = self.credential_feedback.get(&kind) {
            form = form.child(
                div()
                    .text_size(sp(13.0))
                    .text_color(theme.text_secondary)
                    .child(feedback.clone()),
            );
        }
        form
    }
    fn setup_choice(
        &self,
        step: Step,
        detail: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = Theme::current(cx);
        self.control_button(
            format!("setup-choice-{}", index(step)),
            "",
            cx,
            move |this, window, cx| this.set_setup_step(step, window, cx),
        )
        .w_full()
        .h_auto()
        .min_h(px(72.0))
        .px(px(16.0))
        .py(px(14.0))
        .gap(px(14.0))
        .rounded(px(14.0))
        .bg(theme.ticket)
        .border_color(theme.ticket_border)
        .shadow(elevation(&theme, Elevation::Rest))
        .hover(move |style| style.bg(theme.ticket).border_color(theme.border_strong))
        .child(
            avatar_tile(40.0, theme.accent_soft, gpui::transparent_black()).child(icon(
                step_icon(step),
                18.0,
                theme.accent,
            )),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(sp(14.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title(step)),
                )
                .child(
                    div()
                        .text_size(sp(13.0))
                        .text_color(theme.text_secondary)
                        .child(detail),
                ),
        )
        .child(icon("icons/chevron-right.svg", 16.0, theme.text_secondary))
    }
    fn setup_field(
        &self,
        label: &'static str,
        id: &'static str,
        input: Entity<TextInput>,
        image: &'static str,
        cx: &App,
    ) -> Div {
        let theme = Theme::current(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(sp(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .child(label),
            )
            .child(
                TextField::new(id, input)
                    .comfortable()
                    .icon(image, 16.0)
                    .w_full(),
            )
    }
    fn setup_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        if event.keystroke.key == "escape" {
            self.leave_setup(window, cx);
            cx.stop_propagation();
            return;
        }
        // Keep text-editing keys with the field; page navigation also works
        // when a button is focused.
        let editing = self
            .credential_inputs
            .values()
            .any(|input| input.read(cx).focus().is_focused(window))
            || [
                &self.gateway_url_input,
                &self.gateway_invite_input,
            ]
            .into_iter()
            .any(|input| input.read(cx).focus().is_focused(window));
        if editing {
            return;
        }
        let scroll = &self.onboarding_ui.scroll;
        let offset = scroll.offset();
        let max = scroll.max_offset().y;
        let next = match event.keystroke.key.as_str() {
            "up" => offset.y + px(40.0),
            "down" => offset.y - px(40.0),
            "home" => Pixels::ZERO,
            "end" => -max,
            "pageup" => offset.y + scroll.bounds().size.height * 0.9,
            "pagedown" => offset.y - scroll.bounds().size.height * 0.9,
            _ => return,
        }
        .clamp(-max, Pixels::ZERO);
        scroll.set_offset(point(offset.x, next));
        cx.stop_propagation();
        cx.notify();
    }
    pub(super) fn render_onboarding(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let step = self.onboarding_ui.step;
        let client_corners = match window.window_decorations() {
            gpui::Decorations::Client { tiling } => Some(tiling),
            _ => None,
        };
        let header = div()
            .flex()
            .items_center()
            .h(px(48.0))
            .gap(px(10.0))
            .px(px(16.0))
            .when(cfg!(target_os = "macos"), |s| s.pl(px(80.0)))
            .children(self.render_client_window_controls(
                super::window_chrome::WindowControlSide::Left,
                window,
                cx,
            ))
            .child(
                self.window_drag_region(
                    div()
                        .id("setup-window-drag-region")
                        .flex_1()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            avatar_tile(26.0, theme.primary, theme.primary)
                                .rounded(px(8.0))
                                .child(icon("icons/ion.svg", 15.0, theme.on_primary)),
                        )
                        .child(
                            div()
                                .text_size(sp(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Set up Ion"),
                        ),
                    cx,
                ),
            )
            .children(self.render_client_window_controls(
                super::window_chrome::WindowControlSide::Right,
                window,
                cx,
            ));
        let mut form = div()
            .w_full()
            .max_w(px(680.0))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .p(px(28.0))
            .rounded(px(20.0))
            .border_1()
            .border_color(theme.ticket_border)
            .bg(theme.ticket)
            .shadow(elevation(&theme, Elevation::Float));
        if step != Step::Welcome {
            // A stepper on the shared segmented track: the current step rises,
            // steps still waiting on the user carry a lime dot.
            let mut navigation = segmented_track(&theme).flex_wrap();
            for next in Step::ALL.into_iter().filter(|s| *s != Step::Welcome) {
                let active = next == step;
                let pending = self.setup_needs_attention(next);
                navigation = navigation.child(
                    segment(format!("setup-step-{}", index(next)), "", active, &theme)
                        .h(px(30.0))
                        .gap(px(7.0))
                        .child(icon(
                            step_icon(next),
                            13.0,
                            if active {
                                theme.accent
                            } else {
                                theme.text_tertiary
                            },
                        ))
                        .child(title(next))
                        .when(pending && !active, |segment| {
                            segment.child(div().size(px(6.0)).rounded_full().bg(theme.primary))
                        })
                        .on_activation(cx, move |this, window, cx| {
                            this.set_setup_step(next, window, cx)
                        }),
                );
            }
            form = form.child(div().flex().child(navigation));
        }
        form = form.child(
            div()
                .mt(px(4.0))
                .flex()
                .items_center()
                .gap(px(14.0))
                .child(
                    avatar_tile(44.0, theme.accent_soft, gpui::transparent_black())
                        .rounded(px(13.0))
                        .child(icon(step_icon(step), 20.0, theme.accent)),
                )
                .child(
                    div()
                        .font_family(crate::md::render::MONO_FAMILY)
                        .text_size(sp(22.0))
                        .line_height(sp(30.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title(step)),
                ),
        );
        match step {
            Step::Welcome => {
                form = form.child(
                    div()
                        .text_size(sp(14.0))
                        .text_color(theme.text_secondary)
                        .child("Choose what to connect. Finish the rest later."),
                );
                for (next, detail) in [
                    (
                        Step::Models,
                        "Use the agents installed on this computer",
                    ),
                    (Step::Apps, "Optional: connect apps your agents use"),
                    (Step::Speech, "Download local English dictation"),
                    (Step::Gateway, "Use this computer from your phone"),
                ] {
                    form = form.child(self.setup_choice(next, detail, cx));
                }
            }
            Step::Models => {
                form = form.child(
                    div()
                        .text_size(sp(14.0))
                        .line_height(sp(21.0))
                        .text_color(theme.text_secondary)
                        .child("Ion runs the coding agents already on this computer, with your own sign-in. No Ion account or key is needed."),
                );
                let ready: Vec<_> = ProviderKind::ALL
                    .into_iter()
                    .filter(|kind| {
                        *kind != ProviderKind::Nebius && self.provider_enabled(*kind)
                    })
                    .collect();
                let mut list = div().flex().flex_col().gap(px(8.0));
                for kind in &ready {
                    let version = self.provider_versions.get(kind).cloned().flatten();
                    list = list.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(provider_mark(
                                &theme,
                                *kind,
                                18.0,
                                provider_color(&theme, *kind),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(sp(14.0))
                                    .child(kind.display_name()),
                            )
                            .child(
                                div()
                                    .text_size(sp(12.5))
                                    .text_color(theme.text_secondary)
                                    .child(version.map_or_else(
                                        || "Installed".to_owned(),
                                        |version| format!("Installed · {version}"),
                                    )),
                            ),
                    );
                }
                if ready.is_empty() {
                    list = list.child(div().text_size(sp(14.0)).child(
                        if self.provider_detection_checked_at.is_none() {
                            "Looking for installed agents…"
                        } else {
                            "No coding agent found. Install Claude Code, Codex or another supported agent, sign in to it, then check again."
                        },
                    ));
                }
                form = form
                    .child(list)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.0))
                            .child(self.control_button(
                                "setup-detect-harnesses",
                                "Check again",
                                cx,
                                |this, _, cx| {
                                    this.refresh_provider_detection(None);
                                    cx.notify();
                                },
                            ))
                            .child(self.control_button(
                                "setup-harnesses",
                                "Manage agents",
                                cx,
                                |this, window, cx| {
                                    this.setup_settings(SettingsPage::Providers, window, cx)
                                },
                            ))
                            .child(self.control_button(
                                "setup-personal-nebius",
                                if self.onboarding_ui.personal_nebius {
                                    "Hide Nebius"
                                } else {
                                    "Add a Nebius key (optional)"
                                },
                                cx,
                                |this, _, cx| {
                                    this.onboarding_ui.personal_nebius =
                                        !this.onboarding_ui.personal_nebius;
                                    this.credential_inputs[&Kind::NebiusTokenFactoryApiKey]
                                        .update(cx, |input, cx| input.set_secure(true, cx));
                                    cx.notify();
                                },
                            )),
                    );
                if self.onboarding_ui.personal_nebius {
                    let personal = matches!(
                        self.credential_statuses.get(&Kind::NebiusTokenFactoryApiKey),
                        Some(
                            CredentialStatus::StoredInVault
                                | CredentialStatus::ManagedFile
                                | CredentialStatus::MemoryOnly
                        )
                    );
                    form = form
                        .child(
                            div()
                                .text_size(sp(12.5))
                                .text_color(theme.text_secondary)
                                .child("Nebius is a paid hosted service. Usage is billed by Nebius to the project that owns the key."),
                        )
                        .child(self.setup_credential_form(
                            Kind::NebiusTokenFactoryApiKey,
                            "Token Factory API key",
                            cx,
                        ))
                        .child(
                            self.control_button(
                                "setup-open-tokenfactory",
                                "Open Token Factory",
                                cx,
                                |_, _, cx| cx.open_url("https://tokenfactory.nebius.com/"),
                            )
                            .child(icon(
                                "icons/external-link.svg",
                                14.0,
                                theme.text_secondary,
                            )),
                        );
                    if personal {
                        form = form.child(self.setup_personal_project(cx));
                        form = form.child(self.credential_button(
                            Kind::NebiusTokenFactoryApiKey,
                            CredentialAction::Delete,
                            "Remove personal key",
                            cx,
                        ));
                    }
                }
            }
            Step::Apps => {
                form=form.child(div().text_size(sp(14.0)).text_color(theme.text_secondary)
                    .child(if self.cloud_ui.managed_apps { "Choose an app, then sign in to connect it." }
                        else { "App connections are not enabled for this account yet. Skip and connect later." }))
                    .child(self.control_button("setup-connect-apps","Connect apps",cx,|this,window,cx|this.setup_apps(window,cx)))
                    .child(self.control_button("setup-personal-apps","Personal Composio project…",cx,|this,window,cx|this.setup_settings(SettingsPage::Providers,window,cx)));
            }
            Step::Speech => {
                form = form
                    .child(
                        div()
                            .text_size(sp(14.0))
                            .line_height(sp(21.0))
                            .text_color(theme.text_secondary)
                            .child("Parakeet 110M · English · about 146 MB · runs locally"),
                    )
                    .child(
                        div()
                            .text_size(sp(13.0))
                            .text_color(theme.text_secondary)
                            .child("Phone dictation uses this paired desktop."),
                    )
                    .child(self.control_button(
                        "setup-download-speech",
                        if self.speech_busy {
                            "Cancel download"
                        } else {
                            "Download / verify Parakeet"
                        },
                        cx,
                        |this, _, cx| {
                            if this.speech_busy {
                                this.cancel_speech_recording(cx);
                            } else {
                                this.prepare_local_speech_model(cx);
                            }
                        },
                    ));
                if let Some(feedback) = &self.speech_feedback {
                    form = form.child(
                        div()
                            .text_size(sp(13.0))
                            .text_color(theme.text_secondary)
                            .child(feedback.clone()),
                    );
                }
                if let Some(status) = &self.speech_runtime_status {
                    form = form.child(
                        div()
                            .text_size(sp(13.0))
                            .text_color(theme.text_secondary)
                            .child(status.clone()),
                    );
                }
            }
            Step::Gateway => {
                let connected = self.cloud_ui.status.connected;
                form = form
                    .child(
                        div()
                            .text_size(sp(14.0))
                            .line_height(sp(21.0))
                            .text_color(theme.text_secondary)
                            .child("Pair a phone over your own network for free, with no account. Link to Ion only to reach this computer from elsewhere."),
                    )
                    .child(self.control_button(
                        "setup-pair-phone",
                        "Pair a phone on this network",
                        cx,
                        |this, window, cx| this.setup_settings(SettingsPage::Daemon, window, cx),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(icon("icons/laptop.svg", 22.0, theme.text_secondary))
                            .child(if connected {
                                "Desktop linked to Ion"
                            } else {
                                "Link this desktop for phone access"
                            }),
                    )
                    .child(self.control_button(
                        "setup-cloud-connect",
                        if connected {
                            "Test connection"
                        } else {
                            "Link desktop"
                        },
                        cx,
                        move |this, _, cx| {
                            this.run_cloud_action(
                                if connected {
                                    super::cloud_account::CloudAction::Refresh
                                } else {
                                    super::cloud_account::CloudAction::Connect
                                },
                                cx,
                            )
                        },
                    ))
                    .child(self.control_button(
                        "setup-personal-gateway",
                        if self.onboarding_ui.personal_gateway {
                            "Hide personal gateway"
                        } else {
                            "Use my own gateway…"
                        },
                        cx,
                        |this, _, cx| {
                            this.onboarding_ui.personal_gateway =
                                !this.onboarding_ui.personal_gateway;
                            cx.notify();
                        },
                    ));
                if let Some(feedback) = &self.cloud_ui.feedback {
                    form = form.child(
                        div()
                            .text_size(sp(13.0))
                            .text_color(theme.text_secondary)
                            .child(feedback.clone()),
                    );
                }
                if self.onboarding_ui.personal_gateway {
                    form = form
                        .child(
                            div()
                                .text_size(sp(13.0))
                                .text_color(theme.text_secondary)
                                .child("Use your gateway's HTTPS URL and one-use owner invite."),
                        )
                        .child(self.setup_field(
                            "Gateway URL",
                            "setup-gateway-url",
                            self.gateway_url_input.clone(),
                            "icons/server.svg",
                            cx,
                        ))
                        .child(self.setup_field(
                            "One-use pairing invite",
                            "setup-gateway-invite",
                            self.gateway_invite_input.clone(),
                            "icons/lock.svg",
                            cx,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(self.gateway_button(GatewayAction::Pair, "Pair gateway", cx))
                                .child(self.credential_button(
                                    Kind::GatewayPairingToken,
                                    CredentialAction::Test,
                                    "Test pairing",
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .text_size(sp(13.0))
                                .text_color(theme.text_secondary)
                                .child(self.setup_status(Kind::GatewayPairingToken)),
                        );
                    if connected {
                        form = form.child(div().text_size(sp(12.5)).text_color(theme.text_secondary)
                            .child("Disconnect Ion Cloud in account settings before pairing another gateway."))
                            .child(self.control_button("setup-account-settings", "Account settings", cx,
                                |this, window, cx| this.setup_settings(SettingsPage::Providers, window, cx)));
                    }
                }
                if let Some(feedback) = self.credential_feedback.get(&Kind::GatewayPairingToken) {
                    form = form.child(
                        div()
                            .text_size(sp(13.0))
                            .text_color(theme.text_secondary)
                            .child(feedback.clone()),
                    );
                }
            }
        }
        let mut actions = div()
            .pt(px(20.0))
            .mt(px(4.0))
            .border_t_1()
            .border_color(theme.border)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.0));
        if let Some(previous) = step.previous() {
            actions = actions.child(self.control_button(
                "setup-back",
                "Back",
                cx,
                move |this, window, cx| this.set_setup_step(previous, window, cx),
            ));
        }
        if step != Step::Welcome && step != Step::Gateway {
            actions = actions.child(self.control_button_tone(
                "setup-skip-step",
                "Skip this step",
                super::workspace_control::ControlTone::Ghost,
                cx,
                |this, window, cx| this.skip_setup_step(window, cx),
            ));
        }
        actions = actions.child(self.control_button_tone(
            "setup-skip-all",
            "Skip for now",
            super::workspace_control::ControlTone::Ghost,
            cx,
            |this, window, cx| this.leave_setup(window, cx),
        ));
        actions = actions.child(div().flex_1()).child(
            self.control_button_tone(
                "setup-next",
                if step == Step::Welcome {
                    "Set up Ion"
                } else if step == Step::Gateway {
                    "Open Ion"
                } else {
                    "Next"
                },
                super::workspace_control::ControlTone::Primary,
                cx,
                |this, window, cx| this.next_setup_step(window, cx),
            )
            .h(px(38.0))
            .px(px(18.0))
            .child(icon("icons/arrow-right.svg", 14.0, theme.on_primary)),
        );
        form = form.child(actions).child(
            div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .text_size(sp(12.0))
                .line_height(sp(18.0))
                .text_color(theme.text_secondary)
                .child(icon("icons/settings.svg", 14.0, theme.text_secondary))
                .child("Finish skipped steps from the top bar."),
        );
        div()
            .id("ion-onboarding")
            .track_focus(&self.onboarding_ui.focus)
            .tab_group()
            .tab_index(0)
            .tab_stop(true)
            .focus_visible(|s| s.border_1().border_color(theme.accent))
            .size_full()
            .flex()
            .flex_col()
            .text_color(theme.text)
            .font_family(".SystemUIFont")
            .when_some(client_corners, |root, tiling| {
                let radius = px((super::window_chrome::CLIENT_FRAME_ROUNDING - 1.0).max(0.0));
                root.when(!(tiling.top || tiling.left), |r| r.rounded_tl(radius))
                    .when(!(tiling.top || tiling.right), |r| r.rounded_tr(radius))
                    .when(!(tiling.bottom || tiling.left), |r| r.rounded_bl(radius))
                    .when(!(tiling.bottom || tiling.right), |r| r.rounded_br(radius))
            })
            .bg(theme.canvas)
            .relative()
            .overflow_hidden()
            .on_key_down(cx.listener(|this, event, window, cx| this.setup_key(event, window, cx)))
            .children(super::home::glow_field(&theme))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(
                        div()
                            .id("onboarding-scroll")
                            .track_scroll(&self.onboarding_ui.scroll)
                            .overflow_y_scroll()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .p(px(28.0))
                            .child(form),
                    ),
            )
            .into_any_element()
    }
}
