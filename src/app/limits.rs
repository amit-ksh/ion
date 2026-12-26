//! Warnings that come while there is still something to do about them: a chat
//! that is nearly full, or a plan limit that is nearly used up. Ion says so
//! and offers the way on. It never switches or shortens anything by itself.
use super::home_overview::CLOSE_TO_LIMIT;
use super::usage_meter::{context_percent, plan_key};
use super::*;
use crate::ui::ActivationExt;
use crate::ui::parts::{Tone, button};
use crate::usage::{PlanUsage, reset_label};
use waku_client::usage_ledger::{UsageLedgerQuery, UsageLedgerSummary};

/// A chat this full is worth a decision; at the second step it is urgent.
const CONTEXT_STEPS: [f64; 2] = [CLOSE_TO_LIMIT, 95.0];
/// Early enough to finish a thought, late enough not to nag.
const PLAN_STEP: f64 = 90.0;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Warning {
    LimitReached {
        resets_at: Option<i64>,
    },
    ChatFilling {
        percent: f64,
    },
    LimitClose {
        label: String,
        percent: f64,
        resets_at: Option<i64>,
    },
}
impl Warning {
    /// What "not now" silences: this step, not the ones after it.
    fn key(&self, session: &AgentSession) -> Option<String> {
        match self {
            Self::LimitReached { .. } => None,
            Self::ChatFilling { percent } => {
                let step = CONTEXT_STEPS.iter().filter(|step| percent >= *step).count();
                Some(format!("chat-{}-{step}", session.id))
            }
            Self::LimitClose {
                label, resets_at, ..
            } => {
                let (provider, account) = plan_key(session);
                Some(format!(
                    "plan-{}-{account:?}-{label}-{resets_at:?}",
                    provider.id()
                ))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct LimitsUi {
    silenced: HashSet<String>,
    /// Tokens each opened task has used, read when its usage is shown.
    tasks: HashMap<Uuid, UsageLedgerSummary>,
}
impl LimitsUi {
    pub(super) fn task(&self, id: Uuid) -> Option<&UsageLedgerSummary> {
        self.tasks.get(&id)
    }
}

/// The most pressing thing about this task, if any. A used-up plan stops the
/// work, so it comes first; a full chat quietly makes it worse.
fn warning(session: &AgentSession, plan: Option<&PlanUsage>, now: i64) -> Option<Warning> {
    let windows = || {
        plan.into_iter()
            .flat_map(|plan| &plan.windows)
            .filter(|window| window.resets_at.is_none_or(|at| at > now))
    };
    if let Some(window) = windows().find(|window| window.percent >= 100.0) {
        return Some(Warning::LimitReached {
            resets_at: window.resets_at,
        });
    }
    if let Some(percent) = session
        .context_usage
        .and_then(context_percent)
        .filter(|percent| *percent >= CONTEXT_STEPS[0])
    {
        return Some(Warning::ChatFilling { percent });
    }
    windows()
        .filter(|window| window.percent >= PLAN_STEP)
        .max_by(|a, b| a.percent.total_cmp(&b.percent))
        .map(|window| Warning::LimitClose {
            label: window.label.clone(),
            percent: window.percent,
            resets_at: window.resets_at,
        })
}

impl Waku {
    pub(super) fn plan_warning(&self, session: &AgentSession) -> Option<Warning> {
        warning(
            session,
            self.plan_usage.get(&plan_key(session)),
            unix_time() as i64,
        )
    }

    fn who(&self, session: &AgentSession) -> String {
        let provider = session.provider.display_name();
        if self.accounts_for(session.provider).len() > 1 {
            format!(
                "{provider} · {}",
                self.account_label(session.provider, session.account_id)
            )
        } else {
            provider.to_owned()
        }
    }

    /// Whether this harness can shorten its own conversation.
    fn can_shorten(session: &AgentSession) -> bool {
        session
            .available_commands
            .iter()
            .any(|command| command.name.trim_start_matches('/') == "compact")
    }

    fn shorten_chat(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let ready =
            self.state.sessions.iter().any(|session| {
                session.id == id && !session.is_busy() && Self::can_shorten(session)
            });
        if ready {
            self.submit_submission_for_session(
                id,
                ComposerSubmission::plain("/compact".into()),
                cx,
            );
        }
    }

    pub(super) fn render_limit_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.selected_session()?;
        let warning = self.plan_warning(session)?;
        let key = warning.key(session);
        if key
            .as_ref()
            .is_some_and(|key| self.limits.silenced.contains(key))
        {
            return None;
        }
        // Nothing can be done about a chat while its agent is still writing.
        if matches!(warning, Warning::ChatFilling { .. }) && session.is_busy() {
            return None;
        }
        let theme = Theme::current(cx);
        let now = unix_time() as i64;
        let id = session.id;
        let with_reset = |text: String, resets_at: Option<i64>| match resets_at {
            Some(at) => format!("{text} · {}", reset_label(at, now)),
            None => text,
        };
        let mut row = div()
            .px(px(14.0))
            .pb(px(8.0))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .text_body()
            .child(icon("icons/alert.svg", 12.0, theme.warning));
        let say = |text: String| {
            div()
                .flex_1()
                .min_w(px(220.0))
                .line_height(sp(18.0))
                .text_color(theme.text_secondary)
                .child(SharedString::from(text))
        };
        match &warning {
            Warning::LimitReached { resets_at } => {
                row = row
                    .child(say(with_reset(
                        tr!("limits.reached", who = self.who(session)),
                        *resets_at,
                    )))
                    .children(self.continue_menu(
                        "limit-continue",
                        tr!("handoff.continue_with"),
                        session,
                        cx,
                    ));
            }
            Warning::LimitClose {
                label,
                percent,
                resets_at,
            } => {
                row = row
                    .child(say(with_reset(
                        tr!(
                            "limits.close",
                            who = self.who(session),
                            limit = label,
                            percent = format!("{percent:.0}")
                        ),
                        *resets_at,
                    )))
                    .children(self.continue_menu(
                        "limit-continue",
                        tr!("handoff.continue_with"),
                        session,
                        cx,
                    ));
            }
            Warning::ChatFilling { percent } => {
                row = row
                    .child(say(tr!(
                        "limits.chat_filling",
                        percent = format!("{percent:.0}")
                    )))
                    .when(Self::can_shorten(session), |row| {
                        row.child(
                            button("chat-shorten", tr!("limits.shorten"), Tone::Ghost, &theme)
                                .h(px(26.0))
                                .on_activation(cx, move |this, _, cx| this.shorten_chat(id, cx)),
                        )
                    })
                    .child(
                        button(
                            "chat-start-fresh",
                            tr!("limits.start_fresh"),
                            Tone::Secondary,
                            &theme,
                        )
                        .h(px(26.0))
                        .on_activation(cx, move |this, _, cx| this.continue_fresh(id, cx)),
                    );
            }
        }
        if let Some(key) = key {
            row = row.child(
                div()
                    .id("limit-dismiss")
                    .tab_index(0)
                    .size(px(24.0))
                    .flex_none()
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_default()
                    .hover(|style| style.bg(theme.overlay))
                    .focus_visible(|style| style.border_color(theme.accent))
                    .tooltip(Tooltip::text(tr!("limits.dismiss")))
                    .child(icon("icons/x.svg", 11.0, theme.text_tertiary))
                    .on_activation(cx, move |this, _, cx| {
                        this.limits.silenced.insert(key.clone());
                        cx.notify();
                    }),
            );
        }
        Some(row.into_any_element())
    }

    /// Ask what this task has used so far. Its answer shows in the usage panel.
    pub(super) fn refresh_task_usage(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self
            .selected_session()
            .filter(|session| session.has_started())
            .map(|session| session.id)
        else {
            return;
        };
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let query = UsageLedgerQuery {
                project_id: None,
                task_id: Some(id),
                agent_id: None,
                provider: None,
                environment: None,
                kind: None,
                model: None,
                since: None,
                after: None,
                limit: 1,
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    client.request(
                        Uuid::nil(),
                        Uuid::nil(),
                        waku_client::Command::LoadUsageLedger { query },
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Ok(waku_client::ResponsePayload::UsageLedger { page }) = result {
                    this.limits.tasks.insert(id, page.summary);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::PlanWindow;

    fn chat(tokens: u64) -> AgentSession {
        let mut session = AgentSession::new(Uuid::new_v4(), ProviderKind::Claude);
        session.context_usage = Some(ContextUsage {
            tokens,
            window: Some(100_000),
        });
        session
    }
    fn plan(windows: &[(&str, f64, i64)]) -> PlanUsage {
        PlanUsage {
            plan_label: None,
            windows: windows
                .iter()
                .map(|(label, percent, resets_at)| PlanWindow {
                    label: (*label).into(),
                    percent: *percent,
                    resets_at: Some(*resets_at),
                })
                .collect(),
        }
    }

    #[test]
    fn the_most_pressing_warning_wins_and_quiet_tasks_have_none() {
        let calm = plan(&[("5h", 60.0, 500), ("Week", 89.0, 900)]);
        assert_eq!(warning(&chat(50_000), Some(&calm), 100), None);
        assert_eq!(warning(&chat(50_000), None, 100), None);
        let close = plan(&[("5h", 91.0, 500), ("Week", 96.0, 900)]);
        assert_eq!(
            warning(&chat(50_000), Some(&close), 100),
            Some(Warning::LimitClose {
                label: "Week".into(),
                percent: 96.0,
                resets_at: Some(900)
            })
        );
        assert_eq!(
            warning(&chat(84_000), Some(&close), 100),
            Some(Warning::ChatFilling { percent: 84.0 })
        );
        let used_up = plan(&[("5h", 100.0, 500)]);
        assert_eq!(
            warning(&chat(99_000), Some(&used_up), 100),
            Some(Warning::LimitReached {
                resets_at: Some(500)
            })
        );
        // Once it has reset, the old number means nothing.
        assert_eq!(warning(&chat(10), Some(&used_up), 600), None);
    }

    #[test]
    fn not_now_silences_one_step_and_a_used_up_plan_cannot_be_silenced() {
        let session = chat(0);
        let key = |percent| Warning::ChatFilling { percent }.key(&session);
        assert_eq!(key(81.0), key(93.0));
        assert_ne!(key(81.0), key(96.0));
        assert_ne!(
            key(81.0),
            Warning::ChatFilling { percent: 81.0 }.key(&chat(0))
        );
        assert_eq!(
            Warning::LimitReached { resets_at: None }.key(&session),
            None
        );
        let limit = |resets_at| {
            Warning::LimitClose {
                label: "5h".into(),
                percent: 92.0,
                resets_at: Some(resets_at),
            }
            .key(&session)
        };
        // The same limit warns again in its next period.
        assert_ne!(limit(500), limit(18_500));
    }
}
