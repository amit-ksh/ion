//! The parts of Home that are not conversations: board tasks that came back to
//! you, and what is left of each plan and budget. Everything opens its source.
use super::*;
use crate::ui::ActivationExt;
use crate::usage::{PlanWindow, reset_label};
use waku_client::board::{Board, BoardState, BudgetScope};

const RETURNED_LIMIT: usize = 3;
/// From here on a limit is worth a thought before starting something large.
pub(super) const CLOSE_TO_LIMIT: f64 = 80.0;

/// Board tasks a person has to look at, stopped work before finished work.
fn returned(board: &Board) -> Vec<(Uuid, String, BoardState)> {
    let mut tasks: Vec<_> = board
        .tasks
        .iter()
        .filter(|task| matches!(task.state, BoardState::Blocked | BoardState::Review))
        .collect();
    tasks.sort_by_key(|task| {
        (
            task.state != BoardState::Blocked,
            std::cmp::Reverse(task.updated_at),
        )
    });
    tasks
        .into_iter()
        .map(|task| {
            (
                task.id,
                format!("#{} {}", task.number, task.title),
                task.state,
            )
        })
        .collect()
}

/// Close to its end a limit says when it starts over, because then that is
/// what decides what to do.
fn lane_value(window: &PlanWindow, now: i64) -> String {
    match window
        .resets_at
        .filter(|_| window.percent >= CLOSE_TO_LIMIT)
    {
        Some(at) => format!("{:.0}% · {}", window.percent, reset_label(at, now)),
        None => format!("{:.0}%", window.percent),
    }
}
/// One limit as "5h ▬▬── 42%".
fn lane(window: &PlanWindow, now: i64, theme: &Theme) -> Div {
    let close = window.percent >= CLOSE_TO_LIMIT;
    let value = lane_value(window, now);
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(7.0))
        .text_color(theme.text_tertiary)
        .child(SharedString::from(window.label.clone()))
        .child(
            div()
                .w(px(54.0))
                .child(super::usage_meter::meter_bar(theme, window.percent)),
        )
        .child(
            div()
                .min_w(px(32.0))
                .text_color(if close {
                    theme.warning
                } else {
                    theme.text_secondary
                })
                .child(SharedString::from(value)),
        )
}

impl Waku {
    /// Rows for what came back from the board and what waits for a decision.
    pub(super) fn render_home_returned(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let tasks = returned(self.control_ui.board.snapshot());
        let decisions = self.waiting_decisions();
        let theme = Theme::current(cx);
        let more = tasks.len().saturating_sub(RETURNED_LIMIT);
        let mut rows = Vec::new();
        if decisions > 0 {
            rows.push(
                self.home_row("home-decisions".into(), &theme)
                    .child(icon("icons/alert.svg", 13.0, theme.warning))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text)
                            .child(if decisions == 1 {
                                tr!("home.decision_waiting")
                            } else {
                                tr!("home.decisions_waiting", count = decisions)
                            }),
                    )
                    .on_activation(cx, |this, _, cx| {
                        this.open_workspace_page(super::workspace_control::Page::Decisions, cx)
                    })
                    .into_any_element(),
            );
        }
        for (id, title, state) in tasks.into_iter().take(RETURNED_LIMIT) {
            let (label, path, color) = match state {
                BoardState::Blocked => (
                    tr!("home.returned_blocked"),
                    "icons/alert.svg",
                    theme.warning,
                ),
                _ => (
                    tr!("home.returned_review"),
                    "icons/check.svg",
                    theme.success,
                ),
            };
            rows.push(
                self.home_row(format!("home-board-{id}"), &theme)
                    .child(icon(path, 13.0, color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text)
                            .child(SharedString::from(title)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.text_tertiary)
                            .child(label),
                    )
                    .on_activation(cx, move |this, _, cx| this.open_board_task(id, cx))
                    .into_any_element(),
            );
        }
        if more > 0 {
            rows.push(
                self.home_row("home-board-more".into(), &theme)
                    .pl(px(33.0))
                    .text_color(theme.text_secondary)
                    .child(tr!("home.returned_more", count = more))
                    .on_activation(cx, |this, _, cx| {
                        this.open_workspace_page(super::workspace_control::Page::Board, cx)
                    })
                    .into_any_element(),
            );
        }
        rows
    }

    fn home_row(&self, id: String, theme: &Theme) -> Stateful<Div> {
        let theme = *theme;
        div()
            .id(SharedString::from(id))
            .tab_index(0)
            .w_full()
            .min_h(px(32.0))
            .px(px(10.0))
            .py(px(5.0))
            .rounded(radius::MEDIUM)
            .border_1()
            .border_color(gpui::transparent_black())
            .flex()
            .items_center()
            .gap(px(10.0))
            .cursor_default()
            .text_body()
            .hover(move |style| style.bg(theme.overlay))
            .focus_visible(move |style| style.border_color(theme.accent))
    }

    /// An empty Home offers the three ways work begins, besides just asking.
    pub(super) fn render_home_starts(&self, cx: &mut Context<Self>) -> AnyElement {
        use super::workspace_control::Page;
        let theme = Theme::current(cx);
        let mut start = |path: &'static str, title: String, text: String, page: Page| {
            div()
                .id(SharedString::from(format!("home-start-{}", page.label())))
                .tab_index(0)
                .min_h(px(112.0))
                .p(px(14.0))
                .rounded(radius::LARGE)
                .border_1()
                .border_color(theme.ticket_border)
                .bg(theme.ticket)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .cursor_default()
                .hover(move |style| style.border_color(theme.border_strong))
                .focus_visible(move |style| style.border_color(theme.accent))
                .child(icon(path, 15.0, theme.accent))
                .child(
                    div()
                        .text_body()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text)
                        .child(title),
                )
                .child(
                    div()
                        .text_body()
                        .line_height(sp(18.0))
                        .text_color(theme.text_secondary)
                        .child(text),
                )
                .on_activation(cx, move |this, _, cx| this.open_workspace_page(page, cx))
        };
        div()
            .id("home-starts")
            .w_full()
            .grid()
            .grid_cols(3)
            .gap(px(12.0))
            .child(start(
                "icons/list.svg",
                tr!("home.start_board"),
                tr!("home.start_board_text"),
                Page::Board,
            ))
            .child(start(
                "icons/bot.svg",
                tr!("home.start_agent"),
                tr!("home.start_agent_text"),
                Page::Teams,
            ))
            .child(start(
                "icons/git-branch.svg",
                tr!("home.start_loop"),
                tr!("home.start_loop_text"),
                Page::Workflows,
            ))
            .into_any_element()
    }

    /// Plan limits Ion has already fetched, and budgets close to their end.
    pub(super) fn render_home_usage(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = Theme::current(cx);
        let now = unix_time() as i64;
        let mut rows = Vec::new();
        for provider in super::usage_meter::PLAN_USAGE_PROVIDERS {
            let several = self.accounts_for(provider).len() > 1;
            let mut accounts: Vec<_> = self
                .plan_usage
                .iter()
                .filter(|((kind, _), _)| *kind == provider)
                .collect();
            accounts.sort_by_key(|((_, account), _)| *account);
            for ((_, account), plan) in accounts {
                if plan.windows.is_empty() {
                    continue;
                }
                let name = if several {
                    format!(
                        "{} · {}",
                        provider.display_name(),
                        self.account_label(provider, *account)
                    )
                } else {
                    provider.display_name().to_owned()
                };
                let key = account.map_or_else(|| "default".into(), |id| id.simple().to_string());
                rows.push(
                    self.home_row(format!("home-plan-{}-{key}", provider.id()), &theme)
                        .child(provider_mark(
                            &theme,
                            provider,
                            12.0,
                            provider_color(&theme, provider),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.text)
                                .child(SharedString::from(name)),
                        )
                        .children(plan.windows.iter().map(|window| lane(window, now, &theme)))
                        .on_activation(cx, |this, _, cx| this.open_usage_settings(cx)),
                );
            }
        }
        for status in &self.control_ui.board.snapshot().budgets {
            if !status.warns() {
                continue;
            }
            let name = self.budget_name(status.scope, status.id);
            rows.push(
                self.home_row(format!("home-budget-{}", status.id), &theme)
                    .child(icon("icons/gauge.svg", 12.0, theme.warning))
                    .child(div().text_color(theme.text).child(SharedString::from(name)))
                    .child(div().flex_1())
                    .child(div().text_color(theme.warning).child(tr!(
                        "home.budget_used",
                        percent = status.percent().unwrap_or(0)
                    )))
                    .on_activation(cx, |this, _, cx| this.open_board_budgets(cx)),
            );
        }
        if rows.is_empty() {
            return None;
        }
        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .px(px(4.0))
                        .pb(px(4.0))
                        .text_body()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text)
                        .child(tr!("home.usage_title")),
                )
                .children(rows)
                .into_any_element(),
        )
    }

    fn budget_name(&self, scope: BudgetScope, id: Uuid) -> String {
        match scope {
            BudgetScope::Agent => self.board_owner(Some(id)),
            BudgetScope::Project => self.board_project(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_work_leads_and_settled_work_stays_off_home() {
        let task = |number: u32, state: &str, at: u64| {
            serde_json::json!({"id":Uuid::from_u128(u128::from(number)),"number":number,"projectId":Uuid::nil(),"goalId":null,
                "parentId":null,"title":format!("T{number}"),"detail":"","state":state,"owner":null,"thread":null,"note":null,
                "revision":1,"createdAt":1,"updatedAt":at})
        };
        let board: Board = serde_json::from_value(serde_json::json!({"goals":[],"pausedAgents":[],"budgets":[],"tasks":[
            task(1, "review", 50), task(2, "blocked", 10), task(3, "done", 90), task(4, "review", 60), task(5, "working", 95)]}))
        .unwrap();
        let titles: Vec<_> = returned(&board).into_iter().map(|row| row.1).collect();
        assert_eq!(titles, ["#2 T2", "#4 T4", "#1 T1"]);
    }

    #[test]
    fn a_limit_names_its_reset_only_when_it_is_nearly_used_up() {
        let window = |percent| PlanWindow {
            label: "5-hour limit".into(),
            percent,
            resets_at: Some(7_300),
        };
        assert_eq!(lane_value(&window(42.4), 100), "42%");
        assert!(lane_value(&window(85.0), 100).starts_with("85% · "));
    }
}
