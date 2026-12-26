//! What to do next, in one place. Tasks that need you or have finished lead,
//! each with a line on where it stands, so work can be picked up without
//! opening it first. Focus hides everything but the task in front of you.
use super::sidebar::{format_time_ago, session_time_label};
use super::*;
use crate::ui::ActivationExt;
use crate::ui::mascot::{Mascot, Mood, Shape};
use crate::ui::parts::{Tone, button, icon_label_button};
use waku_client::persistence::TaskSummary;

/// Enough to choose from. People follow about three things at once; the
/// sidebar and Conversations keep the rest.
const LIST_LIMIT: usize = 6;

/// Why a task is on the list, in the order it is shown.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Standing {
    NeedsYou,
    /// Finished while you were looking at something else.
    Finished,
    Working,
    /// Ended without an answer, or settled a while ago.
    Failed,
    Settled,
}
impl Standing {
    fn of(session: &AgentSession, finished: &HashSet<Uuid>) -> Self {
        match session.status {
            SessionStatus::Waiting => Self::NeedsYou,
            SessionStatus::Connecting | SessionStatus::Working | SessionStatus::Background => {
                Self::Working
            }
            _ if finished.contains(&session.id) => Self::Finished,
            SessionStatus::Failed => Self::Failed,
            SessionStatus::Idle => Self::Settled,
        }
    }
    /// Failed and settled work share one place, newest first, so a week-old
    /// failure does not stand above today's result.
    fn rank(self) -> u8 {
        match self {
            Self::NeedsYou => 0,
            Self::Finished => 1,
            Self::Working => 2,
            Self::Failed | Self::Settled => 3,
        }
    }
}

#[derive(Default)]
pub(super) struct Attention {
    busy: HashSet<Uuid>,
    finished: HashSet<Uuid>,
    /// What each listed task says, for the `updated_at` it was read at.
    summaries: HashMap<Uuid, (u64, TaskSummary)>,
    loading: bool,
    /// The right panel was open when focus began.
    right_panel_before: bool,
}

/// The list's order: what needs you, what came back, what is running, then
/// the most recent.
fn listed<'a>(sessions: &'a [AgentSession], finished: &HashSet<Uuid>) -> Vec<&'a AgentSession> {
    let mut started: Vec<_> = sessions.iter().filter(|s| s.has_started()).collect();
    started.sort_by_key(|session| {
        (
            Standing::of(session, finished).rank(),
            std::cmp::Reverse(session.last_reply_at.unwrap_or(session.created_at)),
        )
    });
    started
}
/// The next task worth your time, and how many there are. Whoever has waited
/// longest goes first; results can wait until nobody is stuck.
fn next_up(
    sessions: &[AgentSession],
    finished: &HashSet<Uuid>,
    open: &[Uuid],
) -> Option<(Uuid, Standing, usize)> {
    let mut queue: Vec<_> = sessions
        .iter()
        .filter(|session| !open.contains(&session.id) && session.has_started())
        .map(|session| (Standing::of(session, finished), session))
        .filter(|(standing, _)| matches!(standing, Standing::NeedsYou | Standing::Finished))
        .collect();
    queue.sort_by_key(|(standing, session)| {
        (
            *standing,
            session.last_reply_at.unwrap_or(session.created_at),
        )
    });
    let (standing, session) = queue.first()?;
    Some((session.id, *standing, queue.len()))
}

impl Waku {
    /// Notice tasks that stopped working while you were elsewhere.
    pub(super) fn track_attention(&mut self) -> bool {
        let watching = if self.settings_page.is_none() {
            self.tasks_in_view()
        } else {
            Vec::new()
        };
        let busy: HashSet<Uuid> = self
            .state
            .sessions
            .iter()
            .filter(|session| session.is_busy())
            .map(|session| session.id)
            .collect();
        if busy == self.attention.busy
            && !watching
                .iter()
                .any(|id| self.attention.finished.contains(id))
        {
            return false;
        }
        let ui = &mut self.attention;
        let before = ui.finished.len();
        for id in ui.busy.difference(&busy) {
            if !watching.contains(id) && self.state.sessions.iter().any(|s| s.id == *id) {
                ui.finished.insert(*id);
            }
        }
        ui.finished
            .retain(|id| !watching.contains(id) && !busy.contains(id));
        ui.busy = busy;
        ui.finished.len() != before
    }

    fn next_task(&self) -> Option<(Uuid, Standing, usize)> {
        next_up(
            &self.state.sessions,
            &self.attention.finished,
            &self.tasks_in_view(),
        )
    }

    /// The chats on screen: none on a page, two when they are side by side.
    fn tasks_in_view(&self) -> Vec<Uuid> {
        if self.control_ui.page.is_some() {
            return Vec::new();
        }
        [self.state.selected_session, self.task_beside()]
            .into_iter()
            .flatten()
            .collect()
    }

    pub(super) fn has_finished_unseen(&self, id: Uuid) -> bool {
        self.attention.finished.contains(&id)
    }

    pub(super) fn next_task_action(
        &mut self,
        _: &NextTask,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, ..)) = self.next_task() else {
            self.show_success_toast(tr!("attention.nothing_waiting"));
            cx.notify();
            return;
        };
        self.settings_page = None;
        self.select_session(id, cx);
        let focus = self.composer_focus(cx);
        window.focus(&focus, cx);
    }

    /// The header's way on to the next task that needs you.
    pub(super) fn render_next_up(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, standing, count) = self.next_task()?;
        let session = self.state.sessions.iter().find(|s| s.id == id)?;
        let theme = Theme::current(cx);
        let title = super::sidebar::localized_session_title(session);
        let (path, color) = match standing {
            Standing::NeedsYou => ("icons/alert.svg", theme.warning),
            _ => ("icons/check.svg", theme.success),
        };
        Some(
            div()
                .id("next-up")
                .tab_index(0)
                .h(px(28.0))
                .max_w(px(280.0))
                .px(px(10.0))
                .rounded_full()
                .border_1()
                .border_color(theme.border_strong)
                .bg(theme.raised)
                .flex()
                .items_center()
                .gap(px(7.0))
                .cursor_default()
                .text_body()
                .text_color(theme.text)
                .hover(|style| style.bg(theme.overlay_strong))
                .focus_visible(|style| style.border_color(theme.accent))
                .tooltip(Tooltip::text(tr!(
                    "attention.next_up_hint",
                    shortcut = crate::platform::primary_shortcut("⌘J", "Ctrl+J")
                )))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_activation(cx, |this, window, cx| {
                    this.next_task_action(&NextTask, window, cx)
                })
                .child(icon(path, 12.0, color))
                .child(
                    div()
                        .flex_none()
                        .text_color(theme.text_secondary)
                        .child(tr!("attention.next_up")),
                )
                .child(div().min_w_0().truncate().child(SharedString::from(title)))
                .when(count > 1, |pill| {
                    pill.child(
                        div()
                            .flex_none()
                            .text_color(theme.text_tertiary)
                            .child(format!("+{}", count - 1)),
                    )
                })
                .into_any_element(),
        )
    }

    pub(super) fn toggle_focus_action(
        &mut self,
        _: &ToggleFocus,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_focus_mode(!self.state.focus_mode, cx);
    }

    pub(super) fn set_focus_mode(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.state.focus_mode == on {
            return;
        }
        self.state.focus_mode = on;
        if on {
            self.settings_page = None;
            self.control_ui.page = None;
            self.attention.right_panel_before = self.right_panel_visible;
            self.set_sidebar_visible(false, cx);
            self.set_right_panel_visible(false, cx);
        } else {
            self.set_sidebar_visible(true, cx);
            if std::mem::take(&mut self.attention.right_panel_before) {
                self.set_right_panel_visible(true, cx);
            }
        }
        self.save();
        cx.notify();
    }

    pub(super) fn render_focus_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let on = self.state.focus_mode;
        let shortcut = crate::platform::primary_shortcut("⌘.", "Ctrl+.");
        if on {
            return button(
                "leave-focus",
                tr!("attention.leave_focus"),
                Tone::Ghost,
                &theme,
            )
            .h(px(28.0))
            .tooltip(Tooltip::text(tr!(
                "attention.leave_focus_hint",
                shortcut = shortcut
            )))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_activation(cx, |this, _, cx| this.set_focus_mode(false, cx))
            .into_any_element();
        }
        div()
            .id("enter-focus")
            .tab_index(0)
            .size(px(28.0))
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
            .tooltip(Tooltip::text(tr!(
                "attention.focus_hint",
                shortcut = shortcut
            )))
            .child(icon("icons/target.svg", 15.0, theme.text_secondary))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_activation(cx, |this, _, cx| this.set_focus_mode(true, cx))
            .into_any_element()
    }

    /// Read what the listed tasks say, once for each time they change.
    fn refresh_summaries(&mut self, cx: &mut Context<Self>) {
        if self.attention.loading {
            return;
        }
        let known = &self.attention.summaries;
        let wanted: Vec<(Uuid, u64)> = listed(&self.state.sessions, &self.attention.finished)
            .into_iter()
            .take(LIST_LIMIT)
            .filter(|session| {
                known
                    .get(&session.id)
                    .is_none_or(|(at, _)| *at != session.updated_at)
            })
            .map(|session| (session.id, session.updated_at))
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.attention.loading = true;
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let ids = wanted.iter().map(|(id, _)| *id).collect();
            let result = cx
                .background_executor()
                .spawn(async move {
                    client.request(
                        Uuid::nil(),
                        Uuid::nil(),
                        waku_client::Command::LoadTaskSummaries { ids },
                    )
                })
                .await;
            // A task that streams changes many times a second; one look at a
            // time is plenty for a line of text.
            cx.background_executor()
                .timer(Duration::from_millis(700))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.attention.loading = false;
                let Ok(waku_client::ResponsePayload::TaskSummaries { mut summaries }) = result
                else {
                    return;
                };
                for (id, at) in wanted {
                    let summary = summaries
                        .iter()
                        .position(|summary| summary.session_id == id)
                        .map(|index| summaries.swap_remove(index))
                        .unwrap_or_default();
                    this.attention.summaries.insert(id, (at, summary));
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The question or result a task stands at, in one line.
    fn standing_line(&self, session: &AgentSession, standing: Standing) -> String {
        let summary = self.attention.summaries.get(&session.id).map(|(_, s)| s);
        let asked = summary.map(|s| s.asked.as_str()).unwrap_or_default();
        let said = summary.map(|s| s.said.as_str()).unwrap_or_default();
        let runtime = self.runtimes.get(&session.id);
        match standing {
            Standing::NeedsYou => runtime
                .and_then(|runtime| {
                    runtime
                        .pending_permission
                        .as_ref()
                        .map(|permission| permission.title.clone())
                        .or_else(|| {
                            runtime
                                .pending_user_input
                                .as_ref()?
                                .current_question()
                                .map(|question| question.question.clone())
                        })
                })
                .unwrap_or_else(|| tr!("attention.waiting_for_you")),
            Standing::Working if !asked.is_empty() => {
                tr!("attention.working_on", request = asked)
            }
            Standing::Working => tr!("attention.working"),
            Standing::Failed => runtime
                .and_then(|runtime| runtime.last_driver_error.clone())
                .unwrap_or_else(|| tr!("attention.stopped_early")),
            Standing::Finished | Standing::Settled if !said.is_empty() => said.to_owned(),
            Standing::Finished | Standing::Settled => asked.to_owned(),
        }
    }

    pub(super) fn render_continue_list(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.refresh_summaries(cx);
        let theme = Theme::current(cx);
        let sessions = listed(&self.state.sessions, &self.attention.finished);
        let returned = self.render_home_returned(cx);
        if sessions.is_empty() && returned.is_empty() {
            return None;
        }
        let more = sessions.len() > LIST_LIMIT;
        let rows: Vec<AnyElement> = sessions
            .into_iter()
            .take(LIST_LIMIT)
            .map(|session| self.render_continue_row(session, cx))
            .collect();
        Some(
            div()
                .id("continue-list")
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .px(px(10.0))
                        .pb(px(4.0))
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .text_body()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text)
                                .child(tr!("attention.title")),
                        )
                        .when(more, |heading| {
                            heading.child(
                                icon_label_button(
                                    "home-all-tasks",
                                    "icons/list.svg",
                                    tr!("home.all_tasks"),
                                    Tone::Ghost,
                                    &theme,
                                )
                                .h(px(26.0))
                                .on_activation(
                                    cx,
                                    |this, _, cx| {
                                        this.open_workspace_page(
                                            super::workspace_control::Page::Tasks,
                                            cx,
                                        )
                                    },
                                ),
                            )
                        }),
                )
                .children(returned)
                .children(rows)
                .into_any_element(),
        )
    }

    fn render_continue_row(&self, session: &AgentSession, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let id = session.id;
        let now = unix_time();
        let standing = Standing::of(session, &self.attention.finished);
        let (path, color) = match standing {
            Standing::NeedsYou => ("icons/alert.svg", theme.warning),
            Standing::Finished => ("icons/check.svg", theme.success),
            Standing::Working => ("icons/loader-circle.svg", theme.accent),
            Standing::Failed => ("icons/x.svg", theme.danger),
            Standing::Settled => ("icons/check.svg", theme.text_ghost),
        };
        let mark = icon(path, 13.0, color);
        // Waiting is not working, so it shows an age, not a running clock.
        let time = match standing {
            Standing::NeedsYou => session
                .turns
                .last()
                .map(|turn| turn.started_at)
                .or(session.last_reply_at)
                .map(|at| format_time_ago(now.saturating_sub(at))),
            _ => session_time_label(session, now),
        }
        .unwrap_or_default();
        let project = self
            .state
            .projects
            .iter()
            .find(|project| project.id == session.project_id && !project.is_projectless())
            .map(Project::display_name);
        let summary = self
            .attention
            .summaries
            .get(&id)
            .map(|(_, summary)| summary);
        let changed = summary
            .filter(|summary| {
                summary.files > 0 && matches!(standing, Standing::Finished | Standing::Settled)
            })
            .map(|summary| {
                tr!(
                    "attention.changed_files",
                    count = summary.files,
                    added = summary.additions,
                    removed = summary.deletions
                )
            });
        let place = [project, changed]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let line = self.standing_line(session, standing);
        let strong = matches!(standing, Standing::NeedsYou | Standing::Finished);
        div()
            .id(SharedString::from(format!("continue-{id}")))
            .tab_index(0)
            .w_full()
            .px(px(10.0))
            .py(px(8.0))
            .rounded(radius::MEDIUM)
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_default()
            .flex()
            .gap(px(10.0))
            .hover(move |style| style.bg(theme.overlay))
            .focus_visible(move |style| style.border_color(theme.accent))
            .on_activation(cx, move |this, _, cx| this.select_session(id, cx))
            .child(if self.state.characters {
                Mascot::new(
                    SharedString::from(format!("continue-mascot-{id}")),
                    Shape::of(session.provider),
                    match standing {
                        Standing::NeedsYou => Mood::Waiting,
                        Standing::Finished => Mood::Happy,
                        Standing::Working => Mood::of(session.status),
                        Standing::Failed => Mood::Stuck,
                        Standing::Settled => Mood::Resting,
                    },
                    36.0,
                )
                .into_any_element()
            } else {
                div()
                    .pt(px(3.0))
                    .flex_none()
                    .child(if standing == Standing::Working {
                        motion::spin_slow(mark).into_any_element()
                    } else {
                        mark.into_any_element()
                    })
                    .into_any_element()
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .text_body()
                    .line_height(sp(18.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text)
                                    .child(SharedString::from(
                                        super::sidebar::localized_session_title(session),
                                    )),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(theme.text_tertiary)
                                    .child(time),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(if strong {
                                        theme.text_secondary
                                    } else {
                                        theme.text_tertiary
                                    })
                                    .child(SharedString::from(line)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .max_w(px(280.0))
                                    .truncate()
                                    .text_color(theme.text_tertiary)
                                    .child(SharedString::from(place)),
                            ),
                    )
                    .when(standing == Standing::NeedsYou, |body| {
                        body.children(self.render_ticket_pass(id, &theme, cx))
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(status: SessionStatus, at: u64) -> AgentSession {
        let mut session = AgentSession::new(Uuid::new_v4(), ProviderKind::Codex);
        session.status = status;
        session.last_reply_at = Some(at);
        session.messages.push(Message::new(MessageRole::User, "go"));
        session
    }

    #[test]
    fn work_that_needs_you_leads_then_results_then_running_then_recent() {
        let waiting = task(SessionStatus::Waiting, 100);
        let working = task(SessionStatus::Working, 200);
        let fresh = task(SessionStatus::Idle, 150);
        let old_failure = task(SessionStatus::Failed, 120);
        let recent = task(SessionStatus::Idle, 900);
        let finished = HashSet::from([fresh.id]);
        let sessions = [
            recent.clone(),
            old_failure.clone(),
            working.clone(),
            fresh.clone(),
            waiting.clone(),
        ];
        let order: Vec<_> = listed(&sessions, &finished).iter().map(|s| s.id).collect();
        assert_eq!(
            order,
            [waiting.id, fresh.id, working.id, recent.id, old_failure.id]
        );
        let draft = AgentSession::new(Uuid::new_v4(), ProviderKind::Codex);
        assert!(listed(&[draft], &finished).is_empty());
    }

    #[test]
    fn next_up_goes_to_whoever_waited_longest_and_skips_where_you_are() {
        let first = task(SessionStatus::Waiting, 100);
        let second = task(SessionStatus::Waiting, 300);
        let result = task(SessionStatus::Idle, 50);
        let working = task(SessionStatus::Working, 10);
        let finished = HashSet::from([result.id]);
        let sessions = [second.clone(), working, result.clone(), first.clone()];
        let next = |open: &[Uuid]| next_up(&sessions, &finished, open);
        assert_eq!(next(&[]), Some((first.id, Standing::NeedsYou, 3)));
        assert_eq!(next(&[first.id]), Some((second.id, Standing::NeedsYou, 2)));
        // Two chats side by side are both in view.
        assert_eq!(
            next(&[first.id, second.id]),
            Some((result.id, Standing::Finished, 1))
        );
        let sessions = [result.clone(), first.clone()];
        assert_eq!(
            next_up(&sessions, &finished, &[first.id]),
            Some((result.id, Standing::Finished, 1))
        );
        assert_eq!(next_up(&sessions[..1], &HashSet::new(), &[]), None);
    }
}
