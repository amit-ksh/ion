//! Editable, bounded conditional routes. The owner evaluates original JSON evidence.
use super::*;
#[derive(Clone, Copy, PartialEq)]
enum RouteMode {
    Next,
    GoTo,
    Condition,
    Result,
}
/// How long one check command may run before Ion ends it.
const CHECK_TIMEOUT_SECONDS: u32 = 1800;
const DEFAULT_ROUNDS: u8 = 3;
#[derive(Clone, Copy, PartialEq)]
enum ActionMode {
    Team,
    Agent,
    Together,
    Check,
}
impl ActionMode {
    fn label(self) -> &'static str {
        match self {
            Self::Team => "Done by: a team",
            Self::Agent => "Done by: one agent, with its own tools",
            Self::Together => "Done by: several agents side by side",
            Self::Check => "Done by: commands on this computer",
        }
    }
}
/// Who does a stage's work, as edited. Switching keeps every choice.
pub(super) struct ActionUi {
    mode: ActionMode,
    agent: Option<Uuid>,
    commands: Entity<TextInput>,
    branches: Vec<(Option<Uuid>, Entity<TextInput>)>,
}
fn branch_input(text: String, window: &mut Window, cx: &mut App) -> Entity<TextInput> {
    cx.new(|cx| {
        let mut input = TextInput::new(window, cx)
            .multi_line()
            .auto_height_up_to(px(120.0))
            .placeholder("This agent's part, such as the API");
        input.set_content(text, cx);
        input
    })
}
impl ActionUi {
    pub(super) fn new(action: StageAction, window: &mut Window, cx: &mut App) -> Self {
        let parts = match &action {
            StageAction::Together { branches } => branches
                .iter()
                .map(|branch| (Some(branch.agent_id), branch.instructions.clone()))
                .collect(),
            _ => vec![(None, String::new()); 2],
        };
        let branches = parts
            .into_iter()
            .map(|(agent, text)| (agent, branch_input(text, window, cx)))
            .collect();
        let (mode, agent, text) = match action {
            StageAction::Together { .. } => (ActionMode::Together, None, String::new()),
            StageAction::Team => (ActionMode::Team, None, String::new()),
            StageAction::Agent { agent_id } => (ActionMode::Agent, Some(agent_id), String::new()),
            StageAction::Check { commands } => (
                ActionMode::Check,
                None,
                commands
                    .iter()
                    .map(StageCommand::display)
                    .collect::<Vec<_>>()
                    .join(" && "),
            ),
        };
        Self {
            mode,
            agent,
            branches,
            commands: cx.new(|cx| {
                let mut input = TextInput::new(window, cx).placeholder("npm run lint && npm test");
                input.set_content(text, cx);
                input
            }),
        }
    }
    fn draft(&self, cx: &App) -> Result<StageAction, String> {
        Ok(match self.mode {
            ActionMode::Team => StageAction::Team,
            ActionMode::Agent => StageAction::Agent {
                agent_id: self.agent.ok_or("Choose an agent for each agent stage.")?,
            },
            ActionMode::Together => StageAction::Together {
                branches: self
                    .branches
                    .iter()
                    .map(|(agent, part)| {
                        Ok(StageBranch {
                            agent_id: agent.ok_or("Choose an agent for each part.")?,
                            instructions: part.read(cx).content().trim().to_owned(),
                        })
                    })
                    .collect::<Result<_, String>>()?,
            },
            ActionMode::Check => StageAction::Check {
                commands: StageCommand::parse(
                    self.commands.read(cx).content(),
                    CHECK_TIMEOUT_SECONDS,
                )?,
            },
        })
    }
}
pub(super) struct TransitionUi {
    mode: RouteMode,
    target: WorkflowTarget,
    mismatch: WorkflowTarget,
    rounds: u8,
    document: Entity<TextInput>,
    pointer: Entity<TextInput>,
    value: Entity<TextInput>,
}
impl TransitionUi {
    pub(super) fn new(
        transition: WorkflowTransition,
        max_rounds: Option<u8>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let (mode, target, mismatch, document, pointer, value) = match transition {
            WorkflowTransition::Next => (
                RouteMode::Next,
                WorkflowTarget::Finish,
                WorkflowTarget::Finish,
                "route.json".into(),
                "/ready".into(),
                "true".into(),
            ),
            WorkflowTransition::GoTo { target } => (
                RouteMode::GoTo,
                target,
                WorkflowTarget::Finish,
                "route.json".into(),
                "/ready".into(),
                "true".into(),
            ),
            WorkflowTransition::DocumentCondition {
                document,
                pointer,
                equals,
                on_match,
                on_mismatch,
            } => (
                RouteMode::Condition,
                on_match,
                on_mismatch,
                document,
                pointer,
                equals.to_string(),
            ),
            WorkflowTransition::OnResult { on_pass, on_fail } => (
                RouteMode::Result,
                on_pass,
                on_fail,
                "route.json".into(),
                "/ready".into(),
                "true".into(),
            ),
        };
        let mut input = |placeholder: &'static str, content: String, cx: &mut App| {
            cx.new(|cx| {
                let mut input = TextInput::new(window, cx).placeholder(placeholder);
                input.set_content(content, cx);
                input
            })
        };
        Self {
            mode,
            target,
            mismatch,
            rounds: max_rounds.unwrap_or(DEFAULT_ROUNDS),
            document: input("route.json", document, cx),
            pointer: input("/ready", pointer, cx),
            value: input("true", value, cx),
        }
    }
    fn draft(&self, cx: &App) -> Result<WorkflowTransition, String> {
        match self.mode {
            RouteMode::Next => Ok(WorkflowTransition::Next),
            RouteMode::GoTo => Ok(WorkflowTransition::GoTo {
                target: self.target,
            }),
            RouteMode::Result => Ok(WorkflowTransition::OnResult {
                on_pass: self.target,
                on_fail: self.mismatch,
            }),
            RouteMode::Condition => {
                let document = self.document.read(cx).content();
                let pointer = self.pointer.read(cx).content();
                let value = self.value.read(cx).content();
                if document.len() > 128 || pointer.len() > 256 || value.len() > 1024 {
                    return Err(
                        "Keep the condition name, pointer and scalar within their field limits."
                            .into(),
                    );
                }
                let equals: serde_json::Value = serde_json::from_str(value).map_err(
                    |_| "Enter a JSON scalar: true, false, null, a number or a quoted string.",
                )?;
                if equals.is_array()
                    || equals.is_object()
                    || equals.as_str().is_some_and(|s| s.len() > 256)
                {
                    return Err(
                        "Condition values must be JSON scalars of at most 256 bytes.".into(),
                    );
                }
                Ok(WorkflowTransition::DocumentCondition {
                    document: document.to_owned(),
                    pointer: pointer.to_owned(),
                    equals,
                    on_match: self.target,
                    on_mismatch: self.mismatch,
                })
            }
        }
    }
    /// Only a stage that can return to an earlier one carries a limit.
    fn max_rounds(&self, index: usize) -> Option<u8> {
        let back = |target| matches!(target, WorkflowTarget::Stage { index: to } if usize::from(to) <= index);
        (matches!(self.mode, RouteMode::Result | RouteMode::Condition)
            && (back(self.target) || back(self.mismatch)))
        .then_some(self.rounds)
    }
    fn remap(&mut self, mapping: impl Fn(u16) -> u16) {
        for target in [&mut self.target, &mut self.mismatch] {
            if let WorkflowTarget::Stage { index } = target {
                *index = mapping(*index);
            }
        }
    }
}
pub(super) fn target_label(target: WorkflowTarget) -> String {
    match target {
        WorkflowTarget::Stage { index } => format!("Stage {}", index + 1),
        WorkflowTarget::Finish => "Finish workflow".into(),
    }
}
pub(super) fn transition_label(transition: &WorkflowTransition) -> String {
    match transition {
        WorkflowTransition::Next => "Next stage".into(),
        WorkflowTransition::GoTo { target } => target_label(*target),
        WorkflowTransition::DocumentCondition {
            document,
            pointer,
            equals,
            on_match,
            on_mismatch,
        } => format!(
            "{document} {pointer} = {equals} → {}; otherwise {}",
            target_label(*on_match),
            target_label(*on_mismatch)
        ),
        WorkflowTransition::OnResult { on_pass, on_fail } => format!(
            "Pass → {}; fail → {}",
            target_label(*on_pass),
            target_label(*on_fail)
        ),
    }
}
pub(super) fn retry_label(policy: Option<WorkflowRetryPolicy>) -> String {
    match policy {
        None => "Retries: off".into(),
        Some(p) => format!(
            "Retry before effects: up to {} · {}s delay",
            p.max_attempts.saturating_sub(1),
            p.delay_seconds
        ),
    }
}
/// Generated stages carry no team. Default to the team the description
/// addresses, else the one team the current stages share, else the only team.
pub(super) fn default_stage_team(
    prompt: &str,
    teams: &[Team],
    current: impl IntoIterator<Item = Option<Uuid>>,
) -> Option<Uuid> {
    if let Ok(Some(invocation)) = waku_client::teams::mentions::resolve(prompt, teams) {
        return Some(invocation.team_id);
    }
    let mut current = current.into_iter().flatten();
    if let Some(team) = current.next()
        && current.all(|id| id == team)
        && teams.iter().any(|t| t.id == team)
    {
        return Some(team);
    }
    match teams {
        [team] => Some(team.id),
        _ => None,
    }
}
impl Waku {
    pub(super) fn workflow_stage_drafts(&self, cx: &App) -> Result<Vec<WorkflowStage>, String> {
        self.control_ui
            .stages
            .iter()
            .enumerate()
            .map(
                |(
                    index,
                    (
                        title,
                        instructions,
                        gate,
                        team,
                        formats,
                        route,
                        retry,
                        inherit_workspace,
                        action,
                    ),
                )| {
                    let action = action.draft(cx)?;
                    let team_stage = action.is_team();
                    Ok(WorkflowStage {
                        max_rounds: route.max_rounds(index),
                        // These belong to team stages; hidden choices stay in the form.
                        inherit_workspace: team_stage && *inherit_workspace,
                        retry: retry.filter(|_| team_stage),
                        title: title.read(cx).content().to_owned(),
                        instructions: instructions.read(cx).content().to_owned(),
                        requires_decision: *gate,
                        team_id: team.filter(|_| team_stage),
                        required_formats: if team_stage { formats.clone() } else { vec![] },
                        transition: route.draft(cx)?,
                        action,
                    })
                },
            )
            .collect()
    }
    pub(super) fn remove_workflow_stage(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.control_ui.stages.iter().enumerate().any(|(i,s)| i!=index && s.5.mode!=RouteMode::Next && [s.5.target,s.5.mismatch].iter().any(|t|matches!(t,WorkflowTarget::Stage { index: target } if usize::from(*target)==index))) {
            self.control_ui.error=Some("Change incoming routes before removing this stage.".into()); cx.notify(); return
        }
        self.control_ui.stages.remove(index);
        for stage in &mut self.control_ui.stages {
            stage.5.remap(|old| {
                if usize::from(old) > index {
                    old - 1
                } else {
                    old
                }
            });
        }
        self.control_ui.error = None;
        cx.notify();
    }
    pub(super) fn move_workflow_stage(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        if to >= self.control_ui.stages.len() {
            return;
        }
        let map = |old: u16| {
            if usize::from(old) == from {
                to as u16
            } else if usize::from(old) == to {
                from as u16
            } else {
                old
            }
        };
        let mut drafts = match self.workflow_stage_drafts(cx) {
            Ok(v) => v,
            Err(e) => {
                self.control_ui.error = Some(e);
                cx.notify();
                return;
            }
        };
        for stage in &mut drafts {
            match &mut stage.transition {
                WorkflowTransition::GoTo { target } => {
                    if let WorkflowTarget::Stage { index } = target {
                        *index = map(*index);
                    }
                }
                WorkflowTransition::DocumentCondition {
                    on_match,
                    on_mismatch,
                    ..
                } => {
                    for target in [on_match, on_mismatch] {
                        if let WorkflowTarget::Stage { index } = target {
                            *index = map(*index);
                        }
                    }
                }
                WorkflowTransition::OnResult { on_pass, on_fail } => {
                    for target in [on_pass, on_fail] {
                        if let WorkflowTarget::Stage { index } = target {
                            *index = map(*index);
                        }
                    }
                }
                WorkflowTransition::Next => {}
            }
        }
        drafts.swap(from, to);
        let draft = Workflow {
            id: Uuid::nil(),
            name: String::new(),
            project_id: Uuid::nil(),
            prompt: String::new(),
            limits: None,
            stages: drafts,
        };
        if let Err(error) = draft.validate_graph() {
            self.control_ui.error =
                Some(format!("Cannot reorder: {error}. Change the routes first."));
            cx.notify();
            return;
        }
        for stage in &mut self.control_ui.stages {
            stage.5.remap(map);
        }
        self.control_ui.stages.swap(from, to);
        self.control_ui.error = None;
        cx.notify();
    }
    fn render_workflow_target(
        &self,
        index: usize,
        mismatch: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let route = &self.control_ui.stages[index].5;
        let selected = if mismatch {
            route.mismatch
        } else {
            route.target
        };
        let count = self.control_ui.stages.len();
        let weak = cx.entity().downgrade();
        let id = SharedString::from(format!("workflow-target-{index}-{mismatch}"));
        let menu = self.menu_handle(id.clone(), cx);
        let label = if route.mode == RouteMode::Condition {
            format!(
                "{}: {}",
                if mismatch { "Otherwise" } else { "If equal" },
                target_label(selected)
            )
        } else if route.mode == RouteMode::Result {
            format!(
                "{}: {}",
                if mismatch { "On fail" } else { "On pass" },
                target_label(selected)
            )
        } else {
            target_label(selected)
        };
        dropdown_menu(
            form_select(id.clone(), label, &Theme::workspace(cx)),
            id,
            &menu,
            MenuAlign::BelowLeft,
            move |_| {
                // Only the "otherwise" route may return to an earlier stage.
                let first = if mismatch { 0 } else { index + 1 };
                let targets = (first..count)
                    .map(|index| WorkflowTarget::Stage {
                        index: index as u16,
                    })
                    .chain([WorkflowTarget::Finish]);
                targets
                    .map(|target| {
                        let weak = weak.clone();
                        MenuItem::new(target_label(target), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if let Some(stage) = this.control_ui.stages.get_mut(index) {
                                    if mismatch {
                                        stage.5.mismatch = target
                                    } else {
                                        stage.5.target = target
                                    }
                                }
                                cx.notify();
                            });
                        })
                        .selected(target == selected)
                    })
                    .collect()
            },
        )
        .into_any_element()
    }
    pub(super) fn render_workflow_workspace(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.control_ui.stages[index].7;
        toggle_row(
            SharedString::from(format!("workflow-code-{index}")),
            "Start from the previous stage's code",
            selected,
            Theme::workspace(cx),
            cx,
            move |this, _, cx| {
                if index == 0 && !this.control_ui.stages.get(index).is_some_and(|s| s.7) {
                    this.control_ui.error = Some("The first stage cannot inherit code.".into());
                } else if let Some(stage) = this.control_ui.stages.get_mut(index) {
                    stage.7 = !stage.7;
                    this.control_ui.error = None;
                }
                cx.notify();
            },
        )
        .into_any_element()
    }
    pub(super) fn render_workflow_retry(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.control_ui.stages[index].6;
        let weak = cx.entity().downgrade();
        let id = SharedString::from(format!("workflow-retry-{index}"));
        let menu = self.menu_handle(id.clone(), cx);
        dropdown_menu(
            form_select(id.clone(), retry_label(selected), &Theme::workspace(cx)),
            id,
            &menu,
            MenuAlign::BelowLeft,
            move |_| {
                [
                    None,
                    Some(WorkflowRetryPolicy {
                        max_attempts: 2,
                        delay_seconds: 30,
                    }),
                    Some(WorkflowRetryPolicy {
                        max_attempts: 3,
                        delay_seconds: 30,
                    }),
                ]
                .into_iter()
                .map(|policy| {
                    let weak = weak.clone();
                    MenuItem::new(retry_label(policy), move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(stage) = this.control_ui.stages.get_mut(index) {
                                stage.6 = policy;
                            }
                            cx.notify();
                        });
                    })
                    .selected(policy == selected)
                })
                .collect()
            },
        )
        .into_any_element()
    }
    pub(super) fn render_workflow_route(&self, index: usize, cx: &mut Context<Self>) -> Div {
        let theme = Theme::workspace(cx);
        let r = &self.control_ui.stages[index].5;
        let mode = r.mode;
        let team_stage = self.control_ui.stages[index].8.mode == ActionMode::Team;
        let count = self.control_ui.stages.len();
        let weak = cx.entity().downgrade();
        let menu_id = SharedString::from(format!("workflow-route-{index}"));
        let menu = self.menu_handle(menu_id.clone(), cx);
        let mut row = div().flex().flex_col().gap(px(8.0)).child(dropdown_menu(
            form_select(
                menu_id.clone(),
                match mode {
                    RouteMode::Next => "After completion: next stage",
                    RouteMode::GoTo => "After completion: go to",
                    RouteMode::Condition => "After completion: JSON condition",
                    RouteMode::Result => "After completion: by pass or fail",
                },
                &theme,
            ),
            menu_id,
            &menu,
            MenuAlign::BelowLeft,
            move |_| {
                [
                    (RouteMode::Next, "Next stage"),
                    (RouteMode::GoTo, "Choose a later stage or finish"),
                    if team_stage {
                        (RouteMode::Condition, "Choose by a JSON document value")
                    } else {
                        (RouteMode::Result, "Repeat until it passes")
                    },
                ]
                .into_iter()
                .map(|(value, label)| {
                    let weak = weak.clone();
                    MenuItem::new(label, move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(stage) = this.control_ui.stages.get_mut(index) {
                                if stage.5.mode != value {
                                    stage.5.target = if index + 1 < count {
                                        WorkflowTarget::Stage {
                                            index: (index + 1) as u16,
                                        }
                                    } else {
                                        WorkflowTarget::Finish
                                    };
                                    stage.5.mismatch = if value == RouteMode::Result {
                                        WorkflowTarget::Stage { index: 0 }
                                    } else {
                                        WorkflowTarget::Finish
                                    };
                                }
                                stage.5.mode = value;
                            }
                            cx.notify();
                        });
                    })
                    .selected(value == mode)
                })
                .collect()
            },
        ));
        if mode == RouteMode::Condition {
            row=row.child(control_field("JSON document name",r.document.clone(),SharedString::from(format!("workflow-condition-doc-{index}"))))
                .child(control_field("JSON pointer",r.pointer.clone(),SharedString::from(format!("workflow-condition-path-{index}"))))
                .child(control_field("Equals (JSON scalar)",r.value.clone(),SharedString::from(format!("workflow-condition-value-{index}"))))
                .child(div().text_size(sp(12.5)).text_color(theme.text_secondary).child("The stage must publish this JSON document. A missing or invalid value blocks the run for review."));
        }
        if mode != RouteMode::Next {
            row = row.child(self.render_workflow_target(index, false, cx));
        }
        if matches!(mode, RouteMode::Condition | RouteMode::Result) {
            row = row.child(self.render_workflow_target(index, true, cx));
        }
        if self.control_ui.stages[index].5.max_rounds(index).is_some() {
            row = row.child(self.render_workflow_rounds(index, cx));
        }
        row
    }
    fn render_workflow_rounds(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.control_ui.stages[index].5.rounds;
        let label = |rounds: u8| {
            format!(
                "Try again up to {rounds} time{}, then ask me",
                if rounds == 1 { "" } else { "s" }
            )
        };
        let weak = cx.entity().downgrade();
        let id = SharedString::from(format!("workflow-rounds-{index}"));
        let menu = self.menu_handle(id.clone(), cx);
        dropdown_menu(
            form_select(id.clone(), label(selected), &Theme::workspace(cx)),
            id,
            &menu,
            MenuAlign::BelowLeft,
            move |_| {
                [1, 2, 3, 5, 10, 20]
                    .into_iter()
                    .map(|rounds| {
                        let weak = weak.clone();
                        MenuItem::new(label(rounds), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if let Some(stage) = this.control_ui.stages.get_mut(index) {
                                    stage.5.rounds = rounds;
                                }
                                cx.notify();
                            });
                        })
                        .selected(rounds == selected)
                    })
                    .collect()
            },
        )
        .into_any_element()
    }
    /// Who does the work, and the choices that belong to that kind of stage.
    pub(super) fn render_stage_action(&self, index: usize, cx: &mut Context<Self>) -> Div {
        let theme = Theme::workspace(cx);
        let action = &self.control_ui.stages[index].8;
        let mode = action.mode;
        let weak = cx.entity().downgrade();
        let id = SharedString::from(format!("workflow-action-{index}"));
        let menu = self.menu_handle(id.clone(), cx);
        let row = div().flex().flex_col().gap(px(8.0)).child(dropdown_menu(
            form_select(id.clone(), mode.label(), &theme),
            id,
            &menu,
            MenuAlign::BelowLeft,
            move |_| {
                [
                    ActionMode::Agent,
                    ActionMode::Together,
                    ActionMode::Check,
                    ActionMode::Team,
                ]
                .into_iter()
                .map(|value| {
                    let weak = weak.clone();
                    MenuItem::new(value.label(), move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(stage) = this.control_ui.stages.get_mut(index) {
                                stage.8.mode = value;
                                // A route the new kind cannot follow falls back.
                                let team = value == ActionMode::Team;
                                let judged = !team && value != ActionMode::Together;
                                if (!judged && stage.5.mode == RouteMode::Result)
                                    || (!team && stage.5.mode == RouteMode::Condition)
                                {
                                    stage.5.mode = RouteMode::Next;
                                }
                            }
                            cx.notify();
                        });
                    })
                    .selected(value == mode)
                })
                .collect()
            },
        ));
        match mode {
            ActionMode::Team => row
                .child(self.render_stage_team(index, cx))
                .child(self.render_stage_documents(index, cx))
                .child(self.render_workflow_retry(index, cx))
                .child(self.render_workflow_workspace(index, cx)),
            ActionMode::Together => row.child(self.render_stage_branches(index, cx)),
            ActionMode::Agent => row.child(self.render_stage_agent(index, None, cx)).child(
                div()
                    .text_size(sp(12.5))
                    .text_color(theme.text_secondary)
                    .child("Works in a Git worktree made for the run. Open its task to watch or answer it."),
            ),
            ActionMode::Check => row
                .child(control_field(
                    "Commands",
                    action.commands.clone(),
                    SharedString::from(format!("workflow-commands-{index}")),
                ))
                .child(
                    div()
                        .text_size(sp(12.5))
                        .text_color(theme.text_secondary)
                        .child("Passes when every command exits with 0. Ion asks once per project before running a new command."),
                ),
        }
    }
    /// Two to six agents, each with a part of its own.
    fn render_stage_branches(&self, index: usize, cx: &mut Context<Self>) -> Div {
        let theme = Theme::workspace(cx);
        let branches = &self.control_ui.stages[index].8.branches;
        let count = branches.len();
        let mut list = div().flex().flex_col().gap(px(10.0));
        for (part, (_, input)) in branches.iter().enumerate() {
            list = list
                .child(self.render_stage_agent(index, Some(part), cx))
                .child(
                    TextField::new(
                        SharedString::from(format!("workflow-part-{index}-{part}")),
                        input.clone(),
                    )
                    .w_full(),
                )
                .when(count > MIN_BRANCHES, |list| {
                    list.child(self.control_button(
                        format!("workflow-part-remove-{index}-{part}"),
                        "Remove this part",
                        cx,
                        move |this, _, cx| {
                            if let Some(stage) = this.control_ui.stages.get_mut(index)
                                && part < stage.8.branches.len()
                            {
                                stage.8.branches.remove(part);
                            }
                            cx.notify();
                        },
                    ))
                });
        }
        if count < MAX_BRANCHES {
            list = list.child(self.control_button(
                format!("workflow-part-add-{index}"),
                "Add an agent",
                cx,
                move |this, window, cx| {
                    let input = branch_input(String::new(), window, cx);
                    if let Some(stage) = this.control_ui.stages.get_mut(index) {
                        stage.8.branches.push((None, input));
                    }
                    cx.notify();
                },
            ));
        }
        list.child(
            div()
                .text_size(sp(12.5))
                .text_color(theme.text_secondary)
                .child("Each agent works in its own copy of the files. Ion joins the changes when all have finished, and asks you if two of them clash. Add a check after this stage."),
        )
    }
    /// The agent of a stage, or of one part of a shared stage.
    fn render_stage_agent(
        &self,
        index: usize,
        part: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let agents: Vec<(Uuid, String)> = self
            .control_ui
            .snapshot
            .records
            .iter()
            .filter_map(|record| match record {
                ControlRecord::Agent(agent) => Some((
                    agent.id,
                    format!("{} · {}", agent.name, agent.provider.display_name()),
                )),
                _ => None,
            })
            .collect();
        let action = &self.control_ui.stages[index].8;
        let selected = part.map_or(action.agent, |part| action.branches[part].0);
        let label = agents
            .iter()
            .find(|(id, _)| Some(*id) == selected)
            .map_or_else(
                || {
                    if agents.is_empty() {
                        "Create an agent on the Teams page first".to_owned()
                    } else {
                        "Choose an agent".to_owned()
                    }
                },
                |(_, name)| format!("Agent: {name}"),
            );
        let weak = cx.entity().downgrade();
        let id = SharedString::from(match part {
            Some(part) => format!("workflow-agent-{index}-{part}"),
            None => format!("workflow-agent-{index}"),
        });
        let menu = self.menu_handle(id.clone(), cx);
        dropdown_menu(
            form_select(id.clone(), label, &Theme::workspace(cx)),
            id,
            &menu,
            MenuAlign::BelowLeft,
            move |_| {
                agents
                    .iter()
                    .map(|(id, name)| {
                        let (weak, id) = (weak.clone(), *id);
                        MenuItem::new(name.clone(), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if let Some(stage) = this.control_ui.stages.get_mut(index) {
                                    match part {
                                        Some(part) => {
                                            if let Some(branch) = stage.8.branches.get_mut(part) {
                                                branch.0 = Some(id);
                                            }
                                        }
                                        None => stage.8.agent = Some(id),
                                    }
                                }
                                cx.notify();
                            });
                        })
                        .selected(Some(id) == selected)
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
    fn team(name: &str) -> Team {
        Team {
            id: Uuid::new_v4(),
            name: name.into(),
            objective: String::new(),
            limits: None,
            members: vec![],
        }
    }
    #[test]
    fn generated_stages_default_only_to_an_unambiguous_team() {
        let teams = [team("Research"), team("Design")];
        let (a, b) = (teams[0].id, teams[1].id);
        assert_eq!(
            default_stage_team("@Design Plan a launch", &teams, []),
            Some(b)
        );
        assert_eq!(
            default_stage_team("Plan", &teams, [Some(a), None, Some(a)]),
            Some(a)
        );
        assert_eq!(default_stage_team("Plan", &teams, [Some(a), Some(b)]), None);
        assert_eq!(default_stage_team("Plan", &teams[..1], []), Some(a));
    }
}
