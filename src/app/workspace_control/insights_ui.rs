//! How a workflow has been doing: one suggestion with its edit ready, the
//! numbers of a typical run, and what each step costs. The daemon works it all
//! out; frames read only the last answer.
use super::*;
use crate::ui::ActivationExt;
use crate::ui::parts::{card, empty_state};
use crate::usage::format_tokens;
use gpui::relative;
use waku_client::workflow_insights::{INSIGHT_MINIMUM, StepInsights, WorkflowInsights};

const CONTENT_WIDTH: f32 = 860.0;

#[derive(Default)]
pub(super) struct InsightsUi {
    pub open: bool,
    workflow: Option<Uuid>,
    data: Option<Rc<WorkflowInsights>>,
    error: Option<String>,
    busy: bool,
    generation: u64,
}

/// "45 s", "18 min", "2 h 5 min": as exact as a glance needs.
fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", (seconds + 30) / 60),
        _ => {
            let minutes = (seconds + 30) / 60;
            match minutes % 60 {
                0 => format!("{} h", minutes / 60),
                rest => format!("{} h {rest} min", minutes / 60),
            }
        }
    }
}
/// Which runs the numbers are about, so nobody has to guess.
fn basis(insights: &WorkflowInsights) -> String {
    let runs = match insights.runs {
        1 => "1 run".to_owned(),
        count => format!("{count} runs"),
    };
    if insights.since_change {
        format!("{runs} since your last change")
    } else {
        format!("Your last {runs}")
    }
}
/// What happened at a step, in words that need no legend.
fn outcome(step: &StepInsights) -> String {
    match (step.attempts, step.failed) {
        (0, _) => "Not reached yet".into(),
        (attempts, 0) if attempts == step.runs => "Always passed".into(),
        (attempts, 0) => format!("Ran {attempts} times, never failed"),
        (attempts, failed) => format!("Failed {failed} of {attempts} times"),
    }
}

impl Waku {
    /// Insights for one workflow, or for the one that ran last.
    pub(super) fn open_insights(&mut self, id: Option<Uuid>, cx: &mut Context<Self>) {
        let known = |id: &Uuid| {
            self.control_ui
                .snapshot
                .records
                .iter()
                .any(|record| matches!(record, ControlRecord::Workflow(w) if w.id == *id))
        };
        let id = id
            .or(self.control_ui.insights.workflow)
            .filter(known)
            .or_else(|| {
                self.control_ui
                    .automation_runs
                    .iter()
                    .filter_map(|run| run.workflow_id)
                    .find(known)
            })
            .or_else(|| {
                self.control_ui
                    .snapshot
                    .records
                    .iter()
                    .find_map(|r| match r {
                        ControlRecord::Workflow(w) => Some(w.id),
                        _ => None,
                    })
            });
        self.control_ui.show_templates = false;
        self.control_ui.automation_history = false;
        self.control_ui.automation_selected = None;
        let ui = &mut self.control_ui.insights;
        ui.open = true;
        if ui.workflow != id {
            ui.workflow = id;
            ui.data = None;
        }
        self.refresh_insights(cx);
    }
    pub(super) fn close_insights(&mut self) {
        self.control_ui.insights.open = false;
    }
    pub(super) fn refresh_insights(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.insights;
        let Some(id) = ui.workflow.filter(|_| ui.open) else {
            cx.notify();
            return;
        };
        ui.generation += 1;
        ui.busy = true;
        ui.error = None;
        let generation = ui.generation;
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    client.request(Uuid::nil(), Uuid::nil(), Rpc::GetWorkflowInsights { id })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let ui = &mut this.control_ui.insights;
                if ui.generation != generation {
                    return;
                }
                ui.busy = false;
                match result {
                    Ok(ResponsePayload::WorkflowInsights { insights }) => {
                        ui.data = Some(Rc::new(insights));
                    }
                    Ok(_) => ui.error = Some("Unexpected answer. Refresh and try again.".into()),
                    Err(error) => ui.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn insights_workflow(&self) -> Option<&Workflow> {
        let id = self.control_ui.insights.workflow?;
        self.control_ui
            .snapshot
            .records
            .iter()
            .find_map(|r| match r {
                ControlRecord::Workflow(w) if w.id == id => Some(w),
                _ => None,
            })
    }
    /// Open the workflow in the editor, with the suggested step already
    /// changed. Nothing is saved until the user saves it.
    fn review_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut workflow) = self.insights_workflow().cloned() else {
            return;
        };
        if let Some(suggestion) = self
            .control_ui
            .insights
            .data
            .as_ref()
            .and_then(|data| data.suggestion.clone())
            && let Some(instructions) = suggestion.instructions
            && let Some(stage) = workflow.stages.get_mut(usize::from(suggestion.step))
        {
            stage.instructions = instructions;
        }
        self.edit_control_record(ControlRecord::Workflow(workflow), cx);
        self.control_ui.name.read(cx).focus().focus(window, cx);
    }

    fn render_insights_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let selected = self.control_ui.insights.workflow;
        let workflows: Vec<(Uuid, String)> = self
            .control_ui
            .snapshot
            .records
            .iter()
            .filter_map(|r| match r {
                ControlRecord::Workflow(w) => Some((w.id, w.name.clone())),
                _ => None,
            })
            .collect();
        let label = self
            .insights_workflow()
            .map_or_else(|| "Choose a workflow".to_owned(), |w| w.name.clone());
        let weak = cx.entity().downgrade();
        let menu = self.menu_handle("insights-workflow-menu", cx);
        dropdown_menu(
            form_select("insights-workflow", label, &theme).max_w(px(360.0)),
            "insights-workflow-menu",
            &menu,
            MenuAlign::BelowLeft,
            move |_| {
                workflows
                    .iter()
                    .map(|(id, name)| {
                        let (weak, id) = (weak.clone(), *id);
                        MenuItem::new(name.clone(), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| this.open_insights(Some(id), cx));
                        })
                        .selected(Some(id) == selected)
                    })
                    .collect()
            },
        )
        .into_any_element()
    }

    pub(super) fn render_insights(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.insights;
        let Some(workflow) = self.insights_workflow() else {
            return empty_state(
                "icons/chart-column.svg",
                "No workflow yet",
                "Create a workflow and run it a few times. Insights then shows which step holds it up.",
                &theme,
            )
            .into_any_element();
        };
        let mut content = div()
            .w_full()
            .max_w(px(CONTENT_WIDTH))
            .pb(px(32.0))
            .flex()
            .flex_col()
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(self.render_insights_picker(cx))
                    .children(ui.data.as_ref().filter(|data| data.runs > 0).map(|data| {
                        div()
                            .text_body()
                            .text_color(theme.text_secondary)
                            .child(basis(data))
                    })),
            );
        if let Some(error) = &ui.error {
            content = content.child(
                div()
                    .text_body()
                    .text_color(theme.danger)
                    .child(error.clone()),
            );
        }
        if let Some(data) = &ui.data {
            if data.runs == 0 {
                content = content.child(
                    empty_state(
                        "icons/chart-column.svg",
                        "No runs yet",
                        "Run this workflow a few times. Insights then shows which step fails, what it costs, and one thing to try.",
                        &theme,
                    )
                    .h(px(280.0)),
                );
            } else {
                content = content
                    .child(self.render_suggestion(data, cx))
                    .child(render_figures(data, &theme))
                    .children(render_comparison(data, &theme))
                    .child(render_steps(data, workflow, &theme));
            }
        } else if ui.busy {
            content = content.child(motion::pulse(Duration::from_millis(1400), move |phase| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .children(
                        [420.0, 560.0, 300.0]
                            .map(|width| crate::ui::parts::loading_bar(width, 14.0, &theme)),
                    )
                    .opacity(pulsating_between(0.45, 0.9)(phase))
                    .into_any_element()
            }));
        }
        div()
            .id("workflow-insights")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(content)
            .into_any_element()
    }

    /// The one thing worth trying next, or why there is nothing to say.
    fn render_suggestion(&self, data: &WorkflowInsights, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let Some(suggestion) = &data.suggestion else {
            let recent = data.now.map_or(0, |now| now.runs);
            let text = if data.before.is_some() && recent < INSIGHT_MINIMUM {
                format!(
                    "You changed this workflow. Ion looks for the next improvement after {INSIGHT_MINIMUM} finished runs."
                )
            } else if data.runs < INSIGHT_MINIMUM {
                format!("Ion suggests an improvement once this has run {INSIGHT_MINIMUM} times.")
            } else {
                "Nothing stands out. This workflow is running well.".to_owned()
            };
            return div()
                .text_body()
                .text_color(theme.text_secondary)
                .child(text)
                .into_any_element();
        };
        let ready = suggestion.instructions.is_some();
        let label = if ready {
            "Review the change"
        } else {
            "Edit workflow"
        };
        card(&theme)
            .p(px(18.0))
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.0))
                    .child(
                        div()
                            .pt(px(2.0))
                            .child(icon("icons/sparkle.svg", 16.0, theme.accent)),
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
                                    .text_title()
                                    .line_height(sp(20.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text)
                                    .child(suggestion.reason.clone()),
                            )
                            .child(
                                div()
                                    .text_body()
                                    .line_height(sp(19.0))
                                    .text_color(theme.text_secondary)
                                    .child(suggestion.advice.clone()),
                            ),
                    ),
            )
            .child(
                div()
                    .pl(px(28.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        crate::ui::parts::button(
                            "insights-review",
                            label,
                            if ready {
                                Tone::Primary
                            } else {
                                Tone::Secondary
                            },
                            &theme,
                        )
                        .on_activation(cx, |this, window, cx| this.review_suggestion(window, cx)),
                    )
                    .when(ready, |row| {
                        row.child(
                            div()
                                .text_meta()
                                .text_color(theme.text_tertiary)
                                .child("Opens the editor. Nothing changes until you save."),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn render_figures(data: &WorkflowInsights, theme: &Theme) -> AnyElement {
    let figure = |value: String, label: String| {
        div()
            .flex_1()
            .min_w(px(130.0))
            .flex()
            .flex_col()
            .gap(px(3.0))
            .child(
                div()
                    .text_page()
                    .line_height(sp(26.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child(value),
            )
            .child(
                div()
                    .text_meta()
                    .line_height(sp(15.0))
                    .text_color(theme.text_tertiary)
                    .child(label),
            )
    };
    let mut rest = Vec::new();
    if data.stopped > 0 {
        rest.push(format!("{} stopped", data.stopped));
    }
    if data.open > 0 {
        rest.push(format!("{} still open", data.open));
    }
    let finished = if rest.is_empty() {
        "runs finished".to_owned()
    } else {
        format!("runs finished · {}", rest.join(" · "))
    };
    let mut row = div().flex().flex_wrap().gap(px(20.0)).child(figure(
        format!("{} of {}", data.completed, data.runs),
        finished,
    ));
    if let Some(seconds) = data.seconds {
        let waiting = data
            .waiting_seconds
            .filter(|waiting| *waiting >= 60)
            .map_or_else(String::new, |waiting| {
                format!(" · {} of it waiting for you", duration(waiting))
            });
        row = row.child(figure(duration(seconds), format!("a typical run{waiting}")));
    }
    if data.completed > 0 {
        row = row.child(match data.tokens {
            Some(tokens) => figure(format_tokens(tokens), "tokens in a typical run".into()),
            None => figure("—".into(), "tokens: not every agent reports them".into()),
        });
    }
    row.into_any_element()
}

/// Whether the last change helped, in runs that got through without a failure.
fn render_comparison(data: &WorkflowInsights, theme: &Theme) -> Option<AnyElement> {
    let now = data.now?;
    let share = |clean: u32, runs: u32| f64::from(clean) / f64::from(runs.max(1));
    let (text, color, path) = match data.before {
        None => (
            format!("{} of {} runs had no failed step.", now.clean, now.runs),
            theme.text_secondary,
            "icons/check.svg",
        ),
        Some(before) => {
            let (was, is) = (share(before.clean, before.runs), share(now.clean, now.runs));
            let text = format!(
                "Since your last change, {} of {} runs had no failed step. Before it, {} of {}.",
                now.clean, now.runs, before.clean, before.runs
            );
            if is > was {
                (text, theme.success, "icons/check.svg")
            } else if is < was {
                (text, theme.warning, "icons/alert.svg")
            } else {
                (text, theme.text_secondary, "icons/check.svg")
            }
        }
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_body()
            .text_color(theme.text_secondary)
            .child(icon(path, 13.0, color))
            .child(text)
            .into_any_element(),
    )
}

fn render_steps(data: &WorkflowInsights, workflow: &Workflow, theme: &Theme) -> AnyElement {
    // The bar compares steps with each other, so the longest one is full.
    let longest = data
        .steps
        .iter()
        .filter_map(|s| s.seconds)
        .max()
        .unwrap_or(0);
    let cell = |text: String, width: f32| {
        div()
            .w(px(width))
            .flex_none()
            .text_right()
            .text_color(theme.text_secondary)
            .child(text)
    };
    let mut rows = card(theme).overflow_hidden().child(
        div()
            .px(px(16.0))
            .h(px(34.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .text_meta()
            .text_color(theme.text_tertiary)
            .child(div().flex_1().child("Step"))
            .child(div().w(px(180.0)).flex_none().child("Result"))
            .child(cell("Time".into(), 84.0).text_color(theme.text_tertiary))
            .child(cell("Tokens".into(), 76.0).text_color(theme.text_tertiary)),
    );
    for (index, step) in data.steps.iter().enumerate() {
        let failed = step.failed > 0;
        let commands = workflow
            .stages
            .get(index)
            .is_some_and(|stage| matches!(stage.action, StageAction::Check { .. }));
        let share = step
            .seconds
            .filter(|_| longest > 0)
            .map(|seconds| seconds as f32 / longest as f32);
        rows = rows.child(
            div()
                .px(px(16.0))
                .py(px(11.0))
                .border_t_1()
                .border_color(theme.border)
                .flex()
                .items_center()
                .gap(px(12.0))
                .text_body()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text)
                                .child(format!("{}. {}", index + 1, step.title)),
                        )
                        .child(
                            div()
                                .h(px(3.0))
                                .w_full()
                                .rounded_full()
                                .bg(theme.overlay)
                                .children(share.map(|share| {
                                    div()
                                        .h_full()
                                        .w(relative(share.clamp(0.01, 1.0)))
                                        .rounded_full()
                                        .bg(theme.gauge)
                                })),
                        ),
                )
                .child(
                    div()
                        .w(px(180.0))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_color(if failed {
                                    theme.warning
                                } else {
                                    theme.text_secondary
                                })
                                .child(outcome(step)),
                        )
                        .children(step.failing_command.clone().map(|command| {
                            div()
                                .truncate()
                                .font_family(crate::md::render::MONO_FAMILY)
                                .text_meta()
                                .text_color(theme.text_tertiary)
                                .child(command)
                        })),
                )
                .child(cell(
                    step.seconds.map_or_else(|| "—".into(), duration),
                    84.0,
                ))
                .child(cell(
                    match step.tokens {
                        _ if commands => "None".into(),
                        Some(tokens) => format_tokens(tokens),
                        None => "—".into(),
                    },
                    76.0,
                )),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(rows)
        .child(
            div()
                .px(px(2.0))
                .text_meta()
                .text_color(theme.text_tertiary)
                .child("Time and tokens are for one typical run, with all its rounds. A dash means it was not recorded."),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_like_sentences() {
        assert_eq!(duration(45), "45 s");
        assert_eq!(duration(89), "1 min");
        assert_eq!(duration(1_080), "18 min");
        assert_eq!(duration(3_600), "1 h");
        assert_eq!(duration(7_500), "2 h 5 min");
        let step = |runs, attempts, failed| StepInsights {
            runs,
            attempts,
            failed,
            ..Default::default()
        };
        assert_eq!(outcome(&step(0, 0, 0)), "Not reached yet");
        assert_eq!(outcome(&step(3, 3, 0)), "Always passed");
        assert_eq!(outcome(&step(3, 5, 0)), "Ran 5 times, never failed");
        assert_eq!(outcome(&step(3, 5, 2)), "Failed 2 of 5 times");
        let mut insights = WorkflowInsights {
            runs: 1,
            ..Default::default()
        };
        assert_eq!(basis(&insights), "Your last 1 run");
        insights.runs = 4;
        insights.since_change = true;
        assert_eq!(basis(&insights), "4 runs since your last change");
    }
}
