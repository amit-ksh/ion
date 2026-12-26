//! Profiles: switching who you work as, and the page that manages them. What a
//! profile remembers lives in `waku_client::profiles`; this keeps the task that
//! has not started yet in step, and shows how much room each sign-in has left.
use super::home_overview::CLOSE_TO_LIMIT;
use super::settings::{settings_group, settings_row};
use super::usage_meter::{PLAN_USAGE_PROVIDERS, PlanKey, meter_bar};
use super::*;
use crate::ui::ActivationExt;
use crate::ui::parts::{Tone, button};
use crate::usage::reset_label;
use waku_client::accounts::ACCOUNT_PROVIDERS;
use waku_client::profiles::{NameProblem, Profiles, TaskDefaults, WorkProfile};

pub(super) struct ProfilesUi {
    name: Entity<TextInput>,
    renaming: Option<Uuid>,
    error: Option<String>,
}
impl ProfilesUi {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            name: cx.new(|cx| {
                TextInput::new(window, cx)
                    .clear_on_escape()
                    .placeholder(tr!("profiles.name_placeholder"))
            }),
            renaming: None,
            error: None,
        }
    }
    pub(super) fn name_input(&self) -> &Entity<TextInput> {
        &self.name
    }
}

fn problem_text(problem: NameProblem) -> String {
    match problem {
        NameProblem::Empty => tr!("profiles.name_empty"),
        NameProblem::TooLong => tr!("profiles.name_too_long"),
        NameProblem::Taken => tr!("profiles.name_taken"),
        NameProblem::TooMany => tr!("profiles.too_many"),
    }
}

/// The two letters a profile is known by.
fn mark(name: &str, size: f32, active: bool, theme: &Theme) -> Div {
    crate::ui::avatar_tile(
        size,
        if active {
            theme.accent_soft
        } else {
            theme.overlay_strong
        },
        gpui::transparent_black(),
    )
    .text_meta()
    .font_weight(FontWeight::SEMIBOLD)
    .text_color(if active {
        theme.accent
    } else {
        theme.text_secondary
    })
    .child(SharedString::from(Profiles::initials(name)))
}

impl Waku {
    /// The sign-ins whose limits are worth knowing, beside each harness's own.
    pub(super) fn profile_plan_keys(&self) -> Vec<PlanKey> {
        self.state
            .profiles
            .list
            .iter()
            .flat_map(|profile| {
                let defaults = self.state.profile_defaults(profile.id).unwrap_or_default();
                defaults
                    .accounts
                    .into_iter()
                    .map(|(provider, account)| (provider, Some(account)))
            })
            .filter(|(provider, _)| PLAN_USAGE_PROVIDERS.contains(provider))
            .collect()
    }

    pub(super) fn profiles_opened(&mut self, cx: &mut Context<Self>) {
        self.profiles.renaming = None;
        self.profiles.error = None;
        self.profiles.name.update(cx, |input, cx| input.clear(cx));
        self.refresh_accounts(cx);
        self.maybe_refresh_plan_usage(cx);
    }

    /// Give a task that has not started the choices new tasks start with.
    pub(super) fn start_draft_afresh(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let provider = self.default_harness();
        let account = self.recent_account(provider);
        let same = provider == self.state.last_provider;
        let (model, effort, tier, window) = if same {
            (
                self.state.last_model.clone(),
                self.state.last_reasoning_effort.clone(),
                self.state.last_service_tier.clone(),
                self.state.last_context_window.clone(),
            )
        } else {
            Default::default()
        };
        let mode = self.state.last_runtime_mode;
        let Some(session) = self
            .state
            .session_mut(id)
            .filter(|session| !session.has_started() && !session.is_busy())
        else {
            return;
        };
        session.provider = provider;
        session.account_id = account;
        session.model = model;
        session.reasoning_effort = effort;
        session.service_tier = tier;
        session.context_window = window;
        session.runtime_mode = mode;
        session.agent_preset = None;
        // A process warmed up for the previous choices is signed in as them.
        self.reset_session_runtime(id);
        self.model_picker_tab = ModelPickerTab::Provider(provider);
        self.refresh_composer_sources(cx);
    }

    /// Work as this profile from here on. A started task keeps its sign-in.
    pub(super) fn use_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if !self.state.switch_profile(id) {
            return;
        }
        let project = self
            .selected_project()
            .filter(|project| !project.is_projectless())
            .map(|project| project.id);
        if let Some(project) = project {
            self.state.remember_project_profile(project);
        }
        if let Some(draft) = self
            .selected_session()
            .filter(|session| !session.has_started())
            .map(|session| session.id)
        {
            self.start_draft_afresh(draft, cx);
        }
        self.save();
        self.maybe_refresh_plan_usage(cx);
        cx.notify();
    }

    fn submit_profile_name(&mut self, cx: &mut Context<Self>) {
        let name = self.profiles.name.read(cx).content().to_owned();
        let result = match self.profiles.renaming {
            Some(id) => self.state.rename_profile(id, &name),
            None => self
                .state
                .add_profile(&name, &tr!("profiles.everyday"))
                .map(|_| ()),
        };
        match result {
            Ok(()) => {
                let added = self.profiles.renaming.take().is_none();
                self.profiles.error = None;
                self.profiles.name.update(cx, |input, cx| input.clear(cx));
                if added
                    && let Some(project) = self
                        .selected_project()
                        .filter(|project| !project.is_projectless())
                        .map(|project| project.id)
                {
                    self.state.remember_project_profile(project);
                }
                self.save();
            }
            Err(problem) => self.profiles.error = Some(problem_text(problem)),
        }
        cx.notify();
    }
    pub(super) fn submit_open_profile_name(&mut self, cx: &mut Context<Self>) {
        if self.settings_page == Some(SettingsPage::Profiles) {
            self.submit_profile_name(cx);
        }
    }

    /// "Claude 42% · Codex 10%": the room left where this profile is signed in.
    fn profile_room(&self, defaults: &TaskDefaults) -> String {
        let now = unix_time() as i64;
        ACCOUNT_PROVIDERS
            .into_iter()
            .filter(|provider| self.provider_enabled(*provider))
            .filter_map(|provider| {
                let key = (provider, defaults.accounts.get(&provider).copied());
                let fullest = self
                    .plan_usage
                    .get(&key)?
                    .windows
                    .iter()
                    .filter(|window| window.resets_at.is_none_or(|at| at > now))
                    .map(|window| window.percent)
                    .max_by(f64::total_cmp)?;
                Some(tr!(
                    "profiles.room",
                    provider = provider.short_name(),
                    percent = format!("{fullest:.0}")
                ))
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// The chip that says who you work as, and switches it.
    pub(super) fn render_profile_switcher(
        &self,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let theme = Theme::current(cx);
        let active = self.state.profiles.active()?;
        let selected = active.id;
        let rows: Vec<(Uuid, String, String)> = self
            .state
            .profiles
            .list
            .iter()
            .map(|profile| {
                let defaults = self.state.profile_defaults(profile.id).unwrap_or_default();
                let room = self.profile_room(&defaults);
                (profile.id, profile.name.clone(), room)
            })
            .collect();
        let weak = cx.entity().downgrade();
        let handle = self.menu_handle(id, cx);
        let trigger = div()
            .id(id)
            .h(px(26.0))
            .max_w(px(150.0))
            .pl(px(3.0))
            .pr(px(8.0))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_default()
            .text_body()
            .text_color(theme.text_secondary)
            .hover(|style| style.bg(theme.overlay))
            .when(handle.is_open(), |chip| chip.bg(theme.overlay_strong))
            .tooltip(Tooltip::text(tr!("profiles.switch_hint")))
            .child(mark(&active.name, 20.0, true, &theme).rounded_full())
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(active.name.clone())),
            );
        Some(
            dropdown_menu(
                trigger,
                SharedString::from(format!("{id}-menu")),
                &handle,
                MenuAlign::BelowLeft,
                move |_| {
                    let mut items: Vec<MenuItem> = rows
                        .iter()
                        .cloned()
                        .map(|(profile, name, room)| {
                            let weak = weak.clone();
                            MenuItem::custom(move |_, cx| {
                                let theme = Theme::current(cx);
                                let current = profile == selected;
                                div()
                                    .w(px(250.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(mark(&name, 26.0, current, &theme))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_color(theme.text)
                                                    .child(SharedString::from(name.clone())),
                                            )
                                            .when(!room.is_empty(), |copy| {
                                                copy.child(
                                                    div()
                                                        .truncate()
                                                        .text_meta()
                                                        .text_color(theme.text_tertiary)
                                                        .child(SharedString::from(room.clone())),
                                                )
                                            }),
                                    )
                                    .when(current, |row| {
                                        row.child(icon("icons/check.svg", 12.0, theme.accent))
                                    })
                                    .into_any_element()
                            })
                            .on_click(move |_, cx| {
                                let _ = weak.update(cx, |this, cx| this.use_profile(profile, cx));
                            })
                        })
                        .collect();
                    items.push(MenuItem::Separator);
                    let weak = weak.clone();
                    items.push(
                        MenuItem::new(tr!("profiles.manage"), move |window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.open_settings_action(&OpenSettings, window, cx);
                                this.open_settings_page(SettingsPage::Profiles, cx);
                            });
                        })
                        .icon("icons/settings.svg"),
                    );
                    items
                },
            )
            .into_any_element(),
        )
    }

    pub(super) fn render_profiles_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let mut page = div().child(
            div()
                .mt(px(8.0))
                .max_w(px(640.0))
                .text_body()
                .line_height(sp(19.0))
                .text_color(theme.text_secondary)
                .child(tr!("profiles.description")),
        );
        for profile in &self.state.profiles.list {
            page = page.child(self.render_profile_card(profile, cx));
        }
        let renaming = self.profiles.renaming.is_some();
        page = page.child(
            settings_group(&theme).child(
                div()
                    .px(px(20.0))
                    .py(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                TextField::new("profile-name", self.profiles.name.clone())
                                    .flex_1()
                                    .max_w(px(320.0)),
                            )
                            .child(
                                button(
                                    "profile-save",
                                    if renaming {
                                        tr!("profiles.rename")
                                    } else {
                                        tr!("profiles.add")
                                    },
                                    Tone::Primary,
                                    &theme,
                                )
                                .on_activation(cx, |this, _, cx| this.submit_profile_name(cx)),
                            )
                            .when(renaming, |row| {
                                row.child(
                                    button(
                                        "profile-rename-cancel",
                                        tr!("common.cancel"),
                                        Tone::Ghost,
                                        &theme,
                                    )
                                    .on_activation(
                                        cx,
                                        |this, _, cx| {
                                            this.profiles.renaming = None;
                                            this.profiles.error = None;
                                            this.profiles
                                                .name
                                                .update(cx, |input, cx| input.clear(cx));
                                            cx.notify();
                                        },
                                    ),
                                )
                            }),
                    )
                    .children(self.profiles.error.clone().map(|error| {
                        div()
                            .text_body()
                            .text_color(theme.danger)
                            .child(SharedString::from(error))
                    }))
                    .when(self.state.profiles.is_empty(), |card| {
                        card.child(
                            div()
                                .text_body()
                                .line_height(sp(18.0))
                                .text_color(theme.text_tertiary)
                                .child(tr!("profiles.first")),
                        )
                    }),
            ),
        );
        page.into_any_element()
    }

    fn render_profile_card(&self, profile: &WorkProfile, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let id = profile.id;
        let active = self.state.profiles.active == Some(id);
        let defaults = self.state.profile_defaults(id).unwrap_or_default();
        let projects = self
            .state
            .projects
            .iter()
            .filter(|project| self.state.profiles.projects.get(&project.id) == Some(&id))
            .map(Project::display_name)
            .collect::<Vec<_>>()
            .join(", ");
        let name = profile.name.clone();
        let mut card = settings_group(&theme).child(
            div()
                .px(px(20.0))
                .py(px(14.0))
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(mark(&name, 32.0, active, &theme))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .truncate()
                                .text_title()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text)
                                .child(SharedString::from(name.clone())),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_body()
                                .text_color(theme.text_tertiary)
                                .child(if projects.is_empty() {
                                    tr!("profiles.no_projects")
                                } else {
                                    projects
                                }),
                        ),
                )
                .child(if active {
                    div()
                        .px(px(10.0))
                        .text_body()
                        .text_color(theme.accent)
                        .child(tr!("profiles.in_use"))
                        .into_any_element()
                } else {
                    button(
                        SharedString::from(format!("profile-use-{id}")),
                        tr!("profiles.use"),
                        Tone::Secondary,
                        &theme,
                    )
                    .on_activation(cx, move |this, _, cx| this.use_profile(id, cx))
                    .into_any_element()
                })
                .child(
                    button(
                        SharedString::from(format!("profile-rename-{id}")),
                        tr!("profiles.rename"),
                        Tone::Ghost,
                        &theme,
                    )
                    .on_activation(cx, move |this, window, cx| {
                        this.profiles.renaming = Some(id);
                        this.profiles.error = None;
                        let name = name.clone();
                        this.profiles
                            .name
                            .update(cx, |input, cx| input.set_content(name, cx));
                        let focus = this.profiles.name.read(cx).focus();
                        window.focus(&focus, cx);
                        cx.notify();
                    }),
                )
                .child(
                    button(
                        SharedString::from(format!("profile-remove-{id}")),
                        tr!("profiles.remove"),
                        Tone::Ghost,
                        &theme,
                    )
                    .on_activation(cx, move |this, _, cx| {
                        this.remove_profile(id, cx);
                    }),
                ),
        );
        let model = self.model_display_name(defaults.provider, defaults.model.as_deref());
        card = card.child(
            settings_row(
                &theme,
                false,
                tr!("profiles.new_tasks"),
                tr!("profiles.new_tasks_hint"),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_body()
                    .text_color(theme.text_secondary)
                    .child(crate::ui::provider_mark(
                        &theme,
                        defaults.provider,
                        13.0,
                        crate::ui::provider_color(&theme, defaults.provider),
                    ))
                    .child(SharedString::from(format!(
                        "{model} · {}",
                        defaults.runtime_mode.label()
                    ))),
            ),
        );
        for provider in ACCOUNT_PROVIDERS {
            if self.provider_enabled(provider) {
                let account = defaults.accounts.get(&provider).copied();
                card = card.child(self.render_profile_account(id, provider, account, cx));
            }
        }
        card.into_any_element()
    }

    /// Which sign-in this profile uses for one harness, and what is left of it.
    fn render_profile_account(
        &self,
        profile: Uuid,
        provider: ProviderKind,
        account: Option<Uuid>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::current(cx);
        let accounts = self.accounts_for(provider);
        let now = unix_time() as i64;
        let limits = self
            .plan_usage
            .get(&(provider, account))
            .map(|plan| plan.windows.clone())
            .unwrap_or_default();
        let menu_id = SharedString::from(format!("profile-account-{}-{profile}", provider.id()));
        let handle = self.menu_handle(menu_id.clone(), cx);
        let weak = cx.entity().downgrade();
        let label = self.account_label(provider, account);
        let choice = if accounts.len() < 2 {
            button(
                SharedString::from(format!("{menu_id}-add")),
                tr!("profiles.add_account"),
                Tone::Ghost,
                &theme,
            )
            .on_activation(cx, move |this, _, cx| {
                this.open_settings_page(SettingsPage::Providers, cx);
            })
            .into_any_element()
        } else {
            dropdown_menu(
                MenuChip::new(menu_id.clone())
                    .label(label)
                    .filled()
                    .selected(handle.is_open()),
                SharedString::from(format!("{menu_id}-menu")),
                &handle,
                MenuAlign::BelowRight,
                move |_| {
                    accounts
                        .iter()
                        .map(|option| {
                            let (weak, id) = (weak.clone(), option.id);
                            MenuItem::new(super::accounts::account_choice(option), move |_, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.choose_profile_account(profile, provider, id, cx)
                                });
                            })
                            .selected(id == account)
                        })
                        .collect()
                },
            )
            .into_any_element()
        };
        div()
            .px(px(20.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(theme.border)
            .flex()
            .items_center()
            .gap(px(16.0))
            .text_body()
            .child(
                div()
                    .w(px(120.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_color(theme.text)
                    .child(crate::ui::provider_mark(
                        &theme,
                        provider,
                        13.0,
                        crate::ui::provider_color(&theme, provider),
                    ))
                    .child(provider.short_name()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .gap(px(16.0))
                    .children(limits.iter().map(|window| {
                        let close = window.percent >= CLOSE_TO_LIMIT;
                        let mut text = format!("{} {:.0}%", window.label, window.percent);
                        if let Some(at) = window.resets_at.filter(|_| close) {
                            text = format!("{text} · {}", reset_label(at, now));
                        }
                        div()
                            .w(px(150.0))
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_meta()
                                    .text_color(if close {
                                        theme.warning
                                    } else {
                                        theme.text_tertiary
                                    })
                                    .child(SharedString::from(text)),
                            )
                            .child(meter_bar(&theme, window.percent))
                    })),
            )
            .child(div().flex_none().child(choice))
            .into_any_element()
    }

    fn choose_profile_account(
        &mut self,
        profile: Uuid,
        provider: ProviderKind,
        account: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        self.state.set_profile_account(profile, provider, account);
        let draft = self
            .selected_session()
            .filter(|session| !session.has_started())
            .map(|session| session.id);
        if self.state.profiles.active == Some(profile)
            && let Some(draft) = draft
        {
            self.start_draft_afresh(draft, cx);
        }
        self.save();
        self.maybe_refresh_plan_usage(cx);
        cx.notify();
    }

    fn remove_profile(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.profiles.renaming == Some(id) {
            self.profiles.renaming = None;
            self.profiles.name.update(cx, |input, cx| input.clear(cx));
        }
        let was_active = self.state.profiles.active == Some(id);
        self.state.remove_profile(id);
        let draft = self
            .selected_session()
            .filter(|session| !session.has_started())
            .map(|session| session.id);
        if was_active && let Some(draft) = draft {
            self.start_draft_afresh(draft, cx);
        }
        self.save();
        cx.notify();
    }
}
