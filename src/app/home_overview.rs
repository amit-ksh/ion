//! The parts of Home that are not conversations: board tasks that came back to
//! you, and what is left of each plan and budget. Everything opens its source.
use super::*;
use crate::ui::ActivationExt;
use crate::usage::{PlanUsage, reset_label};
use waku_client::board::{Board, BoardState, BudgetScope};

const RETURNED_LIMIT: usize = 5;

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

/// "5h 42% · Week 80% · resets in 2h", naming only the fullest window's reset.
fn plan_text(plan: &PlanUsage, now: i64) -> Option<String> {
    let mut parts: Vec<String> = plan
        .windows
        .iter()
        .map(|window| format!("{} {:.0}%", window.label, window.percent))
        .collect();
    let fullest = plan
        .windows
        .iter()
        .max_by(|a, b| a.percent.total_cmp(&b.percent))?;
    if fullest.percent >= 80.0
        && let Some(at) = fullest.resets_at
    {
        parts.push(reset_label(at, now));
    }
    Some(parts.join(" · "))
}

impl Waku {
    pub(super) fn render_home_returned(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tasks = returned(self.control_ui.board.snapshot());
        let decisions = self.waiting_decisions();
        if tasks.is_empty() && decisions == 0 {
            return None;
        }
        let theme = Theme::current(cx);
        let more = tasks.len().saturating_sub(RETURNED_LIMIT);
        let mut list = div().w_full().flex().flex_col().gap(px(4.0)).child(
            div()
                .px(px(4.0))
                .pb(px(4.0))
                .text_size(sp(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(tr!("home.returned_title")),
        );
        if decisions > 0 {
            list = list.child(
                self.home_row("home-decisions".into(), &theme)
                    .child(icon("icons/alert.svg", 12.0, theme.warning))
                    .child(
                        div()
                            .flex_1()
                            .text_color(theme.text)
                            .child(if decisions == 1 {
                                tr!("home.decision_waiting")
                            } else {
                                tr!("home.decisions_waiting", count = decisions)
                            }),
                    )
                    .on_activation(cx, |this, _, cx| {
                        this.open_workspace_page(super::workspace_control::Page::Decisions, cx)
                    }),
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
            list = list.child(
                self.home_row(format!("home-board-{id}"), &theme)
                    .child(icon(path, 12.0, color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.text)
                            .child(SharedString::from(title)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(theme.text_secondary)
                            .child(label),
                    )
                    .on_activation(cx, move |this, _, cx| this.open_board_task(id, cx)),
            );
        }
        if more > 0 {
            list = list.child(
                self.home_row("home-board-more".into(), &theme)
                    .text_color(theme.text_secondary)
                    .child(tr!("home.returned_more", count = more))
                    .on_activation(cx, |this, _, cx| {
                        this.open_workspace_page(super::workspace_control::Page::Board, cx)
                    }),
            );
        }
        Some(list.into_any_element())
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
            .rounded(px(8.0))
            .border_1()
            .border_color(gpui::transparent_black())
            .flex()
            .items_center()
            .gap(px(9.0))
            .cursor_default()
            .text_size(sp(13.0))
            .hover(move |style| style.bg(theme.overlay))
            .focus_visible(move |style| style.border_color(theme.accent))
    }

    /// An empty Home offers the three ways work begins, besides just asking.
    pub(super) fn render_home_starts(&self, columns: usize, cx: &mut Context<Self>) -> AnyElement {
        use super::workspace_control::Page;
        let theme = Theme::current(cx);
        let mut start = |path: &'static str, title: String, text: String, page: Page| {
            div()
                .id(SharedString::from(format!("home-start-{}", page.label())))
                .tab_index(0)
                .min_h(px(112.0))
                .p(px(14.0))
                .rounded(px(12.0))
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
                        .text_size(sp(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(sp(12.5))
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
            .grid_cols(columns.min(3) as u16)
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
                let Some(text) = plan_text(plan, now) else {
                    continue;
                };
                let name = if several {
                    format!(
                        "{} · {}",
                        provider.display_name(),
                        self.account_label(provider, *account)
                    )
                } else {
                    provider.display_name().to_owned()
                };
                let full = plan.windows.iter().any(|window| window.percent >= 80.0);
                let key = account.map_or_else(|| "default".into(), |id| id.simple().to_string());
                rows.push(
                    self.home_row(format!("home-plan-{}-{key}", provider.id()), &theme)
                        .child(provider_mark(
                            &theme,
                            provider,
                            12.0,
                            provider_color(&theme, provider),
                        ))
                        .child(div().text_color(theme.text).child(SharedString::from(name)))
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_color(if full {
                                    theme.warning
                                } else {
                                    theme.text_secondary
                                })
                                .child(SharedString::from(text)),
                        )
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
                        .text_size(sp(13.0))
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
    use crate::usage::PlanWindow;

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
    fn a_plan_names_its_reset_only_when_it_is_nearly_used_up() {
        let window = |label: &str, percent| PlanWindow {
            label: label.into(),
            percent,
            resets_at: Some(7_300),
        };
        let mut plan = PlanUsage {
            plan_label: None,
            windows: vec![window("5h", 42.4), window("Week", 61.0)],
        };
        assert_eq!(plan_text(&plan, 100).unwrap(), "5h 42% · Week 61%");
        plan.windows[0].percent = 85.0;
        assert!(
            plan_text(&plan, 100)
                .unwrap()
                .starts_with("5h 85% · Week 61% · ")
        );
        plan.windows.clear();
        assert_eq!(plan_text(&plan, 100), None);
    }
}
