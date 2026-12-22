//! The board: goals, tasks, who owns them and what each agent may spend. The
//! daemon owns every fact; this page keeps one snapshot and the open editor.
use super::*;
use waku_client::board::*;

const COLUMNS: [BoardState; 6] = [
    BoardState::Backlog,
    BoardState::Ready,
    BoardState::Working,
    BoardState::Blocked,
    BoardState::Review,
    BoardState::Done,
];
/// Cards drawn per column. A longer column says how many it leaves out.
const COLUMN_LIMIT: usize = 60;

#[derive(Clone, Default)]
struct Card {
    id: Uuid,
    title: String,
    /// Project, goal and owner, already joined for display.
    detail: String,
    note: Option<String>,
    subtasks: Option<(usize, usize)>,
}
/// The task being written or changed. `base` is the version it started from.
struct Editor {
    id: Uuid,
    base: Option<BoardTask>,
    project: Uuid,
    goal: Option<Uuid>,
    parent: Option<Uuid>,
    owner: Option<Uuid>,
}
#[derive(Clone, Copy, PartialEq)]
struct BudgetKey {
    scope: BudgetScope,
    id: Uuid,
}
#[derive(Default)]
enum Panel {
    #[default]
    None,
    Task(Editor),
    Goal(Option<Uuid>),
    Agents,
}
pub(in crate::app) struct BoardUi {
    board: Board,
    columns: Rc<Vec<(usize, Vec<Card>)>>,
    loaded: bool,
    loading: bool,
    reload: bool,
    busy: bool,
    error: Option<String>,
    project: Option<Uuid>,
    goal: Option<Uuid>,
    panel: Panel,
    budget: Option<BudgetKey>,
    title: Entity<TextInput>,
    detail: Entity<TextInput>,
    message: Entity<TextInput>,
    limits: [Entity<TextInput>; 3],
}
impl BoardUi {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let number = |window: &mut Window, cx: &mut App| {
            cx.new(|cx| TextInput::new(window, cx).placeholder("No limit"))
        };
        Self {
            board: Board::default(),
            columns: Rc::new(Vec::new()),
            loaded: false,
            loading: false,
            reload: false,
            busy: false,
            error: None,
            project: None,
            goal: None,
            panel: Panel::None,
            budget: None,
            title: cx.new(|cx| TextInput::new(window, cx).placeholder("What needs to happen")),
            detail: cx.new(|cx| {
                TextInput::new(window, cx)
                    .multi_line()
                    .auto_height_up_to(px(220.0))
                    .placeholder("Details, links and what done looks like")
            }),
            message: cx.new(|cx| {
                TextInput::new(window, cx)
                    .multi_line()
                    .auto_height_up_to(px(140.0))
                    .placeholder("What should change?")
            }),
            limits: [number(window, cx), number(window, cx), number(window, cx)],
        }
    }
    pub(in crate::app) fn snapshot(&self) -> &Board {
        &self.board
    }
    fn task(&self, id: Uuid) -> Option<&BoardTask> {
        self.board.tasks.iter().find(|task| task.id == id)
    }
}

/// Newest attention first, otherwise the order people added things in.
fn columns(
    board: &Board,
    project: Option<Uuid>,
    goal: Option<Uuid>,
    owner: impl Fn(&BoardTask) -> String,
    project_name: impl Fn(Uuid) -> String,
) -> Vec<(usize, Vec<Card>)> {
    COLUMNS
        .iter()
        .map(|state| {
            let mut tasks: Vec<_> = board
                .tasks
                .iter()
                .filter(|task| task.state == *state)
                .filter(|task| project.is_none_or(|id| task.project_id == id))
                .filter(|task| goal.is_none_or(|id| task.goal_id == Some(id)))
                .collect();
            if matches!(
                state,
                BoardState::Blocked | BoardState::Review | BoardState::Done
            ) {
                tasks.sort_by_key(|task| std::cmp::Reverse(task.updated_at));
            }
            let total = tasks.len();
            let cards = tasks
                .into_iter()
                .take(COLUMN_LIMIT)
                .map(|task| {
                    let mut detail = vec![format!("#{}", task.number), owner(task)];
                    if project.is_none() {
                        detail.push(project_name(task.project_id));
                    }
                    if goal.is_none()
                        && let Some(goal) = board
                            .goals
                            .iter()
                            .find(|goal| Some(goal.id) == task.goal_id)
                    {
                        detail.push(goal.title.clone());
                    }
                    let children = board
                        .tasks
                        .iter()
                        .filter(|child| child.parent_id == Some(task.id));
                    let (done, all) = children.fold((0, 0), |(done, all), child| {
                        (done + usize::from(child.state.closed()), all + 1)
                    });
                    Card {
                        id: task.id,
                        title: task.title.clone(),
                        detail: detail.join(" · "),
                        note: task
                            .note
                            .as_ref()
                            .filter(|_| matches!(state, BoardState::Blocked | BoardState::Review))
                            .map(|note| note.chars().take(160).collect()),
                        subtasks: (all > 0).then_some((done, all)),
                    }
                })
                .collect();
            (total, cards)
        })
        .collect()
}

/// "12 of 40 runs · 3 of 5 h", and what nobody can count.
fn usage_text(status: &WorkBudgetStatus) -> String {
    let count = crate::usage::format_tokens;
    let mut parts = Vec::new();
    let usage = &status.usage;
    if let Some(limit) = status.budget.tokens {
        parts.push(format!(
            "{} of {} tokens",
            count(usage.tokens),
            count(limit)
        ));
    }
    if let Some(limit) = status.budget.minutes {
        parts.push(format!("{} of {limit} minutes", usage.minutes));
    }
    if let Some(limit) = status.budget.runs {
        parts.push(format!("{} of {limit} runs", usage.runs));
    }
    if usage.unknown_runs > 0 {
        parts.push(format!(
            "tokens unknown for {} {}",
            usage.unknown_runs,
            if usage.unknown_runs == 1 {
                "run"
            } else {
                "runs"
            }
        ));
    }
    parts.join(" · ")
}
/// An empty field means no limit; anything else has to be a whole number.
fn read_limit(text: &str) -> Result<Option<u64>, String> {
    let text: String = text
        .chars()
        .filter(|c| !matches!(c, ',' | '_' | ' '))
        .collect();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse()
        .ok()
        .filter(|limit| *limit > 0)
        .map(Some)
        .ok_or_else(|| "Enter a limit as a whole number, or leave it empty".to_owned())
}

impl Waku {
    fn board_agents(&self) -> Vec<(Uuid, String)> {
        self.control_ui
            .snapshot
            .records
            .iter()
            .filter_map(|record| match record {
                ControlRecord::Agent(agent) => Some((agent.id, agent.name.clone())),
                _ => None,
            })
            .collect()
    }
    pub(in crate::app) fn board_owner(&self, owner: Option<Uuid>) -> String {
        match owner {
            None => "You".into(),
            Some(id) => self
                .board_agents()
                .into_iter()
                .find(|(agent, _)| *agent == id)
                .map_or_else(|| "Removed agent".into(), |(_, name)| name),
        }
    }
    pub(in crate::app) fn board_project(&self, id: Uuid) -> String {
        self.state
            .projects
            .iter()
            .find(|project| project.id == id)
            .map_or_else(|| "Removed project".into(), |project| project.name.clone())
    }
    /// Everything the columns show, prepared once per change.
    pub(super) fn rebuild_board(&mut self) {
        let agents: HashMap<Uuid, String> = self.board_agents().into_iter().collect();
        let ui = &self.control_ui.board;
        let next = columns(
            &ui.board,
            ui.project,
            ui.goal,
            |task| match task.owner {
                None => "You".into(),
                Some(id) => agents
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| "Removed agent".into()),
            },
            |id| self.board_project(id),
        );
        self.control_ui.board.columns = Rc::new(next);
    }

    /// Reload after the daemon reports a change. Requests never pile up: one
    /// that arrives during another runs once afterwards.
    pub(in crate::app) fn refresh_board(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.board;
        if ui.loading || ui.busy {
            ui.reload = true;
            return;
        }
        ui.loading = true;
        ui.reload = false;
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    client.request(
                        Uuid::nil(),
                        Uuid::nil(),
                        Rpc::LoadBoard { project_id: None },
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.control_ui.board.loading = false;
                match result {
                    Ok(ResponsePayload::Board { board }) => this.install_board(board, cx),
                    Ok(_) => {}
                    Err(error) if !this.control_ui.board.loaded => {
                        this.control_ui.board.error =
                            Some(format!("Could not load the board: {error:#}"));
                    }
                    // Keep the last board; the next change tries again.
                    Err(_) => {}
                }
                if this.control_ui.board.reload {
                    this.refresh_board(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn install_board(&mut self, board: Board, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.board;
        ui.board = board;
        ui.loaded = true;
        if ui
            .goal
            .is_some_and(|id| !ui.board.goals.iter().any(|goal| goal.id == id))
        {
            ui.goal = None;
        }
        // Follow outside changes until the person has typed something.
        let reopen = match &ui.panel {
            Panel::Task(editor) => editor.base.as_ref().and_then(|base| {
                let latest = ui.task(base.id);
                let untouched = ui.title.read(cx).content() == base.title
                    && ui.detail.read(cx).content() == base.detail
                    && (editor.goal, editor.parent, editor.owner)
                        == (base.goal_id, base.parent_id, base.owner);
                match latest {
                    None => Some(None),
                    Some(latest) if untouched && latest != base => Some(Some(latest.clone())),
                    Some(_) => None,
                }
            }),
            _ => None,
        };
        match reopen {
            Some(Some(task)) => self.fill_board_editor(task, cx),
            Some(None) => self.control_ui.board.panel = Panel::None,
            None => {}
        }
        self.rebuild_board();
    }

    /// Send one change. The panel stays open with the reason if it fails.
    fn board_request(&mut self, command: Rpc, close: bool, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.board;
        if ui.busy {
            return;
        }
        ui.busy = true;
        ui.error = None;
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.request(Uuid::nil(), Uuid::nil(), command) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.control_ui.board.busy = false;
                match result {
                    Ok(ResponsePayload::Board { board }) => {
                        if close {
                            this.control_ui.board.panel = Panel::None;
                        }
                        this.install_board(board, cx);
                    }
                    Ok(_) => this.control_ui.board.error = Some("Unexpected response".into()),
                    Err(error) => this.control_ui.board.error = Some(format!("{error:#}")),
                }
                if this.control_ui.board.reload {
                    this.refresh_board(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn fill_board_editor(&mut self, task: BoardTask, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.board;
        ui.title
            .update(cx, |input, cx| input.set_content(task.title.clone(), cx));
        ui.detail
            .update(cx, |input, cx| input.set_content(task.detail.clone(), cx));
        ui.panel = Panel::Task(Editor {
            id: task.id,
            project: task.project_id,
            goal: task.goal_id,
            parent: task.parent_id,
            owner: task.owner,
            base: Some(task),
        });
    }
    pub(in crate::app) fn open_board_task(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.open_workspace_page(Page::Board, cx);
        let Some(task) = self.control_ui.board.task(id).cloned() else {
            return;
        };
        self.control_ui.board.error = None;
        self.control_ui
            .board
            .message
            .update(cx, |input, cx| input.clear(cx));
        self.fill_board_editor(task, cx);
        cx.notify();
    }
    fn new_board_task(
        &mut self,
        parent: Option<Uuid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ui = &self.control_ui.board;
        let above = parent.and_then(|id| ui.task(id));
        let goal = above.map_or(ui.goal, |task| task.goal_id);
        let project = above
            .map(|task| task.project_id)
            .or(ui.project)
            .or_else(|| {
                let goal = ui.board.goals.iter().find(|entry| Some(entry.id) == goal)?;
                Some(goal.project_id)
            })
            .or(self.state.selected_project)
            .or_else(|| self.state.projects.first().map(|project| project.id));
        let Some(project) = project else {
            self.control_ui.board.error = Some("Open a project first".into());
            cx.notify();
            return;
        };
        let owner = above.and_then(|task| task.owner);
        let ui = &mut self.control_ui.board;
        ui.error = None;
        ui.title.update(cx, |input, cx| input.clear(cx));
        ui.detail.update(cx, |input, cx| input.clear(cx));
        ui.panel = Panel::Task(Editor {
            id: Uuid::new_v4(),
            base: None,
            project,
            goal,
            parent,
            owner,
        });
        let focus = ui.title.read(cx).focus();
        window.focus(&focus, cx);
        cx.notify();
    }
    fn save_board_editor(&mut self, start: bool, cx: &mut Context<Self>) {
        let ui = &self.control_ui.board;
        let Panel::Task(editor) = &ui.panel else {
            return;
        };
        let task = BoardTaskEdit {
            id: editor.id,
            project_id: editor.project,
            goal_id: editor.goal,
            parent_id: editor.parent,
            title: ui.title.read(cx).content().trim().to_owned(),
            detail: ui.detail.read(cx).content().trim().to_owned(),
            owner: editor.owner,
        };
        let expected_revision = editor.base.as_ref().map(|base| base.revision);
        self.board_request(
            Rpc::SaveBoardTask {
                task,
                expected_revision,
                start,
            },
            true,
            cx,
        );
    }
    fn move_board_card(
        &mut self,
        id: Uuid,
        state: BoardState,
        message: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(revision) = self.control_ui.board.task(id).map(|task| task.revision) else {
            return;
        };
        self.board_request(
            Rpc::MoveBoardTask {
                id,
                expected_revision: revision,
                state,
                message: message.filter(|text| !text.trim().is_empty()),
            },
            true,
            cx,
        );
    }
    pub(in crate::app) fn open_board_budgets(&mut self, cx: &mut Context<Self>) {
        self.open_workspace_page(Page::Board, cx);
        self.control_ui.board.budget = None;
        self.control_ui.board.panel = Panel::Agents;
        cx.notify();
    }
    pub(super) fn set_agent_paused(
        &mut self,
        agent_id: Uuid,
        paused: bool,
        cx: &mut Context<Self>,
    ) {
        self.board_request(Rpc::PauseAgent { agent_id, paused }, false, cx);
    }
    pub(super) fn agent_paused(&self, agent: Uuid) -> bool {
        self.control_ui.board.board.paused_agents.contains(&agent)
    }
    /// Tasks this agent owns that someone else could still take.
    pub(super) fn agent_open_tasks(&self, agent: Uuid) -> usize {
        self.control_ui
            .board
            .board
            .tasks
            .iter()
            .filter(|task| task.owner == Some(agent))
            .filter(|task| !task.state.closed() && task.state != BoardState::Working)
            .count()
    }
    pub(super) fn reassign_agent_tasks(
        &mut self,
        from: Uuid,
        to: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        self.board_request(Rpc::ReassignAgentTasks { from, to }, false, cx);
    }

    pub(super) fn render_board_page(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.board;
        let mut page = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .px(px(28.0))
            .py(px(16.0))
            .child(self.render_board_filters(cx));
        if let Some(error) = &ui.error {
            page = page.child(
                div()
                    .text_size(sp(12.5))
                    .text_color(theme.danger)
                    .child(SharedString::from(error.clone())),
            );
        }
        let main = if ui.loaded && ui.board.tasks.is_empty() && ui.board.goals.is_empty() {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(sp(16.0))
                        .text_color(theme.text)
                        .child("Write down the first task"),
                )
                .child(
                    div()
                        .max_w(px(420.0))
                        .text_center()
                        .text_size(sp(13.0))
                        .text_color(theme.text_secondary)
                        .child("Give it to an agent, or keep it for yourself. Goals and subtasks are there when you need them."),
                )
                .into_any_element()
        } else {
            self.render_board_columns(cx)
        };
        let panel = match &ui.panel {
            Panel::None => None,
            Panel::Task(editor) => Some(self.render_board_editor(editor, cx)),
            Panel::Goal(id) => Some(self.render_goal_editor(*id, cx)),
            Panel::Agents => Some(self.render_agent_budgets(cx)),
        };
        page.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(16.0))
                .child(main)
                .children(panel.map(|panel| {
                    div()
                        .id("board-panel")
                        .w(px(360.0))
                        .flex_none()
                        .h_full()
                        .overflow_y_scroll()
                        .p(px(16.0))
                        .rounded(px(12.0))
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.raised)
                        .child(panel)
                })),
        )
        .into_any_element()
    }

    fn render_board_filters(&self, cx: &mut Context<Self>) -> Div {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.board;
        let projects: Vec<(Option<Uuid>, String)> =
            std::iter::once((None, "All projects".to_owned()))
                .chain(
                    self.state
                        .projects
                        .iter()
                        .map(|project| (Some(project.id), project.name.clone())),
                )
                .collect();
        let goals: Vec<(Option<Uuid>, String)> = std::iter::once((None, "All goals".to_owned()))
            .chain(
                ui.board
                    .goals
                    .iter()
                    .filter(|goal| ui.project.is_none_or(|id| goal.project_id == id))
                    .map(|goal| {
                        let title = if goal.done {
                            format!("{} (reached)", goal.title)
                        } else {
                            goal.title.clone()
                        };
                        (Some(goal.id), title)
                    }),
            )
            .collect();
        let goal = ui.goal;
        let agents_open = matches!(ui.panel, Panel::Agents);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(div().w(px(200.0)).child(self.board_choice(
                "board-project",
                projects,
                ui.project,
                |this, id, _| {
                    this.control_ui.board.project = id;
                    this.control_ui.board.goal = None;
                    this.rebuild_board();
                },
                cx,
            )))
            .child(div().w(px(220.0)).child(self.board_choice(
                "board-goal",
                goals,
                goal,
                |this, id, _| {
                    this.control_ui.board.goal = id;
                    this.rebuild_board();
                },
                cx,
            )))
            .child(self.control_button(
                "board-goal-edit",
                if goal.is_some() {
                    "Edit goal"
                } else {
                    "New goal"
                },
                cx,
                move |this, window, cx| this.open_goal(goal, window, cx),
            ))
            .child(div().flex_1())
            .child(
                self.control_button("board-agents", "Agents and budgets", cx, |this, _, cx| {
                    let ui = &mut this.control_ui.board;
                    ui.budget = None;
                    ui.panel = match ui.panel {
                        Panel::Agents => Panel::None,
                        _ => Panel::Agents,
                    };
                    cx.notify();
                })
                .when(agents_open, |button| button.bg(theme.overlay_strong)),
            )
            .child(
                self.control_button("workspace-create", "New task", cx, |this, window, cx| {
                    this.new_board_task(None, window, cx)
                }),
            )
    }

    /// One dropdown over ids, used by the filters and the editor.
    fn board_choice(
        &self,
        id: &'static str,
        options: Vec<(Option<Uuid>, String)>,
        selected: Option<Uuid>,
        choose: impl Fn(&mut Self, Option<Uuid>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::workspace(cx);
        let label = options
            .iter()
            .find(|(value, _)| *value == selected)
            .map_or_else(|| "Removed".to_owned(), |(_, label)| label.clone());
        let weak = cx.entity().downgrade();
        let menu = self.menu_handle(id, cx);
        let choose = Rc::new(choose);
        dropdown_menu(
            form_select(id, label, &theme)
                .h(px(34.0))
                .text_size(sp(13.0)),
            id,
            &menu,
            MenuAlign::BelowLeft,
            move |_| {
                options
                    .iter()
                    .map(|(value, label)| {
                        let (weak, choose, value) = (weak.clone(), choose.clone(), *value);
                        MenuItem::new(label.clone(), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                choose(this, value, cx);
                                cx.notify();
                            });
                        })
                        .selected(value == selected)
                    })
                    .collect()
            },
        )
    }

    fn render_board_columns(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let open = match &self.control_ui.board.panel {
            Panel::Task(editor) => Some(editor.id),
            _ => None,
        };
        let columns = self.control_ui.board.columns.clone();
        let mut row = div().flex().gap(px(12.0)).items_start().min_h_full();
        for (state, (total, cards)) in COLUMNS.into_iter().zip(columns.iter()) {
            let color = match state {
                BoardState::Blocked => theme.warning,
                BoardState::Working => theme.accent,
                BoardState::Review | BoardState::Done => theme.success,
                _ => theme.text_tertiary,
            };
            let mut column = div()
                .w(px(236.0))
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.0))
                        .text_size(sp(12.5))
                        .child(div().size(px(8.0)).rounded_full().bg(color))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text)
                                .child(state.label()),
                        )
                        .child(
                            div()
                                .text_color(theme.text_tertiary)
                                .child(total.to_string()),
                        ),
                );
            for card in cards {
                let id = card.id;
                column = column.child(
                    div()
                        .id(SharedString::from(format!("board-card-{id}")))
                        .tab_index(0)
                        .focus_visible(|style| style.border_color(theme.accent))
                        .p(px(11.0))
                        .rounded(px(10.0))
                        .border_1()
                        .border_color(if open == Some(id) {
                            theme.accent
                        } else {
                            theme.border
                        })
                        .bg(theme.raised)
                        .cursor_default()
                        .hover(|style| style.bg(theme.overlay))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .on_activation(cx, move |this, _, cx| this.open_board_task(id, cx))
                        .child(
                            div()
                                .text_size(sp(13.0))
                                .text_color(theme.text)
                                .child(SharedString::from(card.title.clone())),
                        )
                        .child(
                            div()
                                .text_size(sp(12.0))
                                .text_color(theme.text_tertiary)
                                .child(SharedString::from(card.detail.clone())),
                        )
                        .children(card.subtasks.map(|(done, all)| {
                            div()
                                .text_size(sp(12.0))
                                .text_color(theme.text_tertiary)
                                .child(format!("{done} of {all} subtasks done"))
                        }))
                        .children(card.note.clone().map(|note| {
                            div()
                                .text_size(sp(12.0))
                                .text_color(theme.text_secondary)
                                .child(SharedString::from(note))
                        })),
                );
            }
            if *total > cards.len() {
                column = column.child(
                    div()
                        .text_size(sp(12.0))
                        .text_color(theme.text_tertiary)
                        .child(format!(
                            "{} more. Choose a project or goal to narrow this down.",
                            total - cards.len()
                        )),
                );
            }
            row = row.child(column);
        }
        div()
            .id("board-columns")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_scroll()
            .child(row)
            .into_any_element()
    }

    fn render_board_editor(&self, editor: &Editor, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.board;
        let task = ui.task(editor.id).cloned();
        let working = task
            .as_ref()
            .is_some_and(|task| task.state == BoardState::Working && task.owner.is_some());
        let label = |text: &'static str| {
            div()
                .text_size(sp(12.5))
                .text_color(theme.text_secondary)
                .child(text)
        };
        let heading = match &task {
            Some(task) => format!("#{} · {}", task.number, task.state.label()),
            None => "New task".to_owned(),
        };
        let mut panel = div().flex().flex_col().gap(px(10.0)).child(
            div()
                .flex()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .text_size(sp(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text)
                        .child(SharedString::from(heading)),
                )
                .child(
                    self.control_button("board-panel-close", "Close", cx, |this, _, cx| {
                        this.control_ui.board.panel = Panel::None;
                        this.control_ui.board.error = None;
                        cx.notify();
                    }),
                ),
        );
        if let Some(note) = task.as_ref().and_then(|task| task.note.clone()) {
            panel = panel.child(
                div()
                    .p(px(10.0))
                    .rounded(px(8.0))
                    .bg(theme.inset)
                    .text_size(sp(12.5))
                    .text_color(theme.text)
                    .child(SharedString::from(note)),
            );
        }
        if let Some(thread) = task.as_ref().and_then(|task| task.thread)
            && self
                .state
                .sessions
                .iter()
                .any(|session| session.id == thread)
        {
            panel = panel.child(self.control_button(
                "board-open-thread",
                "Open conversation",
                cx,
                move |this, _, cx| this.select_session(thread, cx),
            ));
        }
        if working {
            let id = editor.id;
            return panel
                .child(
                    div()
                        .text_size(sp(14.0))
                        .text_color(theme.text)
                        .child(SharedString::from(
                            task.as_ref()
                                .map(|task| task.title.clone())
                                .unwrap_or_default(),
                        )),
                )
                .child(label(
                    "Stop the agent to change this task. Its files stay as they are.",
                ))
                .child(
                    self.control_button("board-stop", "Stop agent", cx, move |this, _, cx| {
                        this.board_request(Rpc::StopBoardTask { id }, false, cx)
                    }),
                )
                .into_any_element();
        }
        let project = editor.project;
        let goals = std::iter::once((None, "No goal".to_owned()))
            .chain(
                ui.board
                    .goals
                    .iter()
                    .filter(|goal| goal.project_id == project)
                    .map(|goal| (Some(goal.id), goal.title.clone())),
            )
            .collect();
        let parents = std::iter::once((None, "No parent task".to_owned()))
            .chain(
                ui.board
                    .tasks
                    .iter()
                    .filter(|other| other.project_id == project && other.id != editor.id)
                    .filter(|other| !other.state.closed() || Some(other.id) == editor.parent)
                    .map(|other| (Some(other.id), format!("#{} {}", other.number, other.title))),
            )
            .collect();
        let owners = std::iter::once((None, "You".to_owned()))
            .chain(
                self.board_agents()
                    .into_iter()
                    .map(|(id, name)| (Some(id), name)),
            )
            .collect();
        panel = panel
            .child(TextField::new("board-title", ui.title.clone()).w_full())
            .child(TextField::new("board-detail", ui.detail.clone()).w_full());
        if editor.base.is_none() {
            let projects = self
                .state
                .projects
                .iter()
                .map(|project| (Some(project.id), project.name.clone()))
                .collect();
            panel = panel.child(label("Project")).child(self.board_choice(
                "board-edit-project",
                projects,
                Some(project),
                |this, id, _| {
                    if let (Panel::Task(editor), Some(id)) = (&mut this.control_ui.board.panel, id)
                        && editor.project != id
                    {
                        editor.project = id;
                        (editor.goal, editor.parent) = (None, None);
                    }
                },
                cx,
            ));
        }
        panel = panel
            .child(label("Owner"))
            .child(self.board_choice(
                "board-edit-owner",
                owners,
                editor.owner,
                |this, id, _| {
                    if let Panel::Task(editor) = &mut this.control_ui.board.panel {
                        editor.owner = id;
                    }
                },
                cx,
            ))
            .child(label("Goal"))
            .child(self.board_choice(
                "board-edit-goal",
                goals,
                editor.goal,
                |this, id, _| {
                    if let Panel::Task(editor) = &mut this.control_ui.board.panel {
                        editor.goal = id;
                    }
                },
                cx,
            ))
            .child(label("Part of"))
            .child(self.board_choice(
                "board-edit-parent",
                parents,
                editor.parent,
                |this, id, _| {
                    if let Panel::Task(editor) = &mut this.control_ui.board.panel {
                        editor.parent = id;
                    }
                },
                cx,
            ));
        let mut actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(self.control_button(
                "board-save",
                if editor.base.is_some() {
                    "Save"
                } else {
                    "Add to backlog"
                },
                cx,
                |this, _, cx| this.save_board_editor(false, cx),
            ));
        let state = task.as_ref().map_or(BoardState::Backlog, |task| task.state);
        if matches!(state, BoardState::Backlog | BoardState::Canceled) {
            actions = actions.child(self.control_button(
                "board-start",
                if editor.owner.is_some() {
                    "Save and start"
                } else {
                    "Save as ready"
                },
                cx,
                |this, _, cx| this.save_board_editor(true, cx),
            ));
        }
        panel = panel.child(actions);
        let Some(task) = task else {
            return panel.into_any_element();
        };
        let id = task.id;
        // Work that came back: accept it, or say what to change.
        if matches!(
            state,
            BoardState::Review | BoardState::Blocked | BoardState::Done
        ) && task.owner.is_some()
        {
            panel = panel
                .child(TextField::new("board-message", ui.message.clone()).w_full())
                .child(self.control_button(
                    "board-return",
                    "Send back to agent",
                    cx,
                    move |this, _, cx| {
                        let message = this.control_ui.board.message.read(cx).content().to_owned();
                        this.move_board_card(id, BoardState::Ready, Some(message), cx)
                    },
                ));
        }
        let mut more = div().flex().flex_wrap().gap(px(8.0));
        for (next, text) in [
            (BoardState::Working, "I'm working on it"),
            (
                BoardState::Done,
                if state == BoardState::Review {
                    "Accept"
                } else {
                    "Mark done"
                },
            ),
            (BoardState::Backlog, "Move to backlog"),
            (BoardState::Canceled, "Cancel task"),
        ] {
            let offered = next != state && (next != BoardState::Working || task.owner.is_none());
            if offered {
                more = more.child(self.control_button(
                    format!("board-move-{}", next.label()),
                    text,
                    cx,
                    move |this, _, cx| this.move_board_card(id, next, None, cx),
                ));
            }
        }
        let revision = task.revision;
        panel
            .child(more)
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(self.control_button(
                        "board-subtask",
                        "Add subtask",
                        cx,
                        move |this, window, cx| this.new_board_task(Some(id), window, cx),
                    ))
                    .child(self.control_button(
                        "board-remove",
                        "Remove",
                        cx,
                        move |this, _, cx| {
                            this.board_request(
                                Rpc::RemoveBoardTask {
                                    id,
                                    expected_revision: revision,
                                },
                                true,
                                cx,
                            )
                        },
                    )),
            )
            .into_any_element()
    }

    fn open_goal(&mut self, goal: Option<Uuid>, window: &mut Window, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.board;
        let saved = ui.board.goals.iter().find(|entry| Some(entry.id) == goal);
        let (title, detail) = saved.map_or_else(Default::default, |goal| {
            (goal.title.clone(), goal.detail.clone())
        });
        ui.error = None;
        ui.title
            .update(cx, |input, cx| input.set_content(title, cx));
        ui.detail
            .update(cx, |input, cx| input.set_content(detail, cx));
        ui.panel = Panel::Goal(goal);
        let focus = ui.title.read(cx).focus();
        window.focus(&focus, cx);
        cx.notify();
    }
    fn save_goal_editor(&mut self, done: bool, cx: &mut Context<Self>) {
        let ui = &self.control_ui.board;
        let Panel::Goal(id) = ui.panel else {
            return;
        };
        let saved = ui.board.goals.iter().find(|goal| Some(goal.id) == id);
        let project = saved
            .map(|goal| goal.project_id)
            .or(ui.project)
            .or(self.state.selected_project)
            .or_else(|| self.state.projects.first().map(|project| project.id));
        let Some(project_id) = project else {
            self.control_ui.board.error = Some("Open a project first".into());
            cx.notify();
            return;
        };
        let goal = Goal {
            id: id.unwrap_or_else(Uuid::new_v4),
            project_id,
            title: ui.title.read(cx).content().trim().to_owned(),
            detail: ui.detail.read(cx).content().trim().to_owned(),
            done,
            created_at: 0,
        };
        self.board_request(Rpc::SaveGoal { goal }, true, cx);
    }
    fn render_goal_editor(&self, id: Option<Uuid>, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.board;
        let saved = ui.board.goals.iter().find(|goal| Some(goal.id) == id);
        let done = saved.is_some_and(|goal| goal.done);
        let project = saved
            .map(|goal| goal.project_id)
            .or(ui.project)
            .or(self.state.selected_project);
        let mut actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(
                self.control_button("goal-save", "Save goal", cx, move |this, _, cx| {
                    this.save_goal_editor(done, cx)
                }),
            );
        if let Some(id) = id {
            actions = actions
                .child(self.control_button(
                    "goal-done",
                    if done { "Reopen" } else { "Goal reached" },
                    cx,
                    move |this, _, cx| this.save_goal_editor(!done, cx),
                ))
                .child(self.control_button(
                    "goal-remove",
                    "Remove goal",
                    cx,
                    move |this, _, cx| this.board_request(Rpc::RemoveGoal { id }, true, cx),
                ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(sp(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .child(if id.is_some() { "Goal" } else { "New goal" }),
            )
            .children(project.map(|id| {
                div()
                    .text_size(sp(12.5))
                    .text_color(theme.text_tertiary)
                    .child(SharedString::from(self.board_project(id)))
            }))
            .child(TextField::new("goal-title", ui.title.clone()).w_full())
            .child(TextField::new("goal-detail", ui.detail.clone()).w_full())
            .child(actions)
            .child(
                self.control_button("goal-close", "Close", cx, |this, _, cx| {
                    this.control_ui.board.panel = Panel::None;
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    fn open_budget(&mut self, key: BudgetKey, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.board;
        let budget = ui
            .board
            .budgets
            .iter()
            .find(|status| (status.scope, status.id) == (key.scope, key.id))
            .map(|status| status.budget.clone())
            .unwrap_or_default();
        for (input, value) in ui
            .limits
            .iter()
            .zip([budget.tokens, budget.minutes, budget.runs])
        {
            let text = value.map(|value| value.to_string()).unwrap_or_default();
            input.update(cx, |input, cx| input.set_content(text, cx));
        }
        ui.error = None;
        ui.budget = Some(key);
        cx.notify();
    }
    fn save_budget(&mut self, key: BudgetKey, cx: &mut Context<Self>) {
        let ui = &self.control_ui.board;
        let read = |index: usize| read_limit(ui.limits[index].read(cx).content());
        let budget = match (read(0), read(1), read(2)) {
            (Ok(tokens), Ok(minutes), Ok(runs)) => WorkBudget {
                tokens,
                minutes,
                runs,
            },
            (Err(error), ..) | (_, Err(error), _) | (.., Err(error)) => {
                self.control_ui.board.error = Some(error);
                cx.notify();
                return;
            }
        };
        self.control_ui.board.budget = None;
        self.board_request(
            Rpc::SaveWorkBudget {
                scope: key.scope,
                id: key.id,
                budget,
            },
            false,
            cx,
        );
    }
    fn render_agent_budgets(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.board;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(
                div()
                    .text_size(sp(13.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .child("Agents"),
            )
            .child(
                div()
                    .text_size(sp(12.5))
                    .text_color(theme.text_tertiary)
                    .child("Agents start when you give them a task. Budgets count work Ion starts, by calendar month."),
            );
        let agents = self.board_agents();
        if agents.is_empty() {
            panel = panel.child(self.control_button(
                "board-first-agent",
                "Create an agent",
                cx,
                |this, _, cx| this.open_workspace_page(Page::Teams, cx),
            ));
        }
        for (id, name) in agents {
            let paused = self.agent_paused(id);
            let working = ui
                .board
                .tasks
                .iter()
                .find(|task| task.owner == Some(id) && task.state == BoardState::Working);
            let state = match (working, paused) {
                (Some(task), true) => format!("Pausing after #{} {}", task.number, task.title),
                (Some(task), false) => format!("Working on #{} {}", task.number, task.title),
                (None, true) => "Paused".into(),
                (None, false) => "Waiting for work".into(),
            };
            panel = panel.child(self.render_budget_row(
                BudgetKey {
                    scope: BudgetScope::Agent,
                    id,
                },
                name,
                Some(state),
                Some(self.control_button(
                    format!("agent-pause-{id}"),
                    if paused { "Resume" } else { "Pause" },
                    cx,
                    move |this, _, cx| this.set_agent_paused(id, !paused, cx),
                )),
                cx,
            ));
        }
        panel = panel.child(
            div()
                .mt(px(6.0))
                .text_size(sp(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child("Projects"),
        );
        for project in &self.state.projects {
            panel = panel.child(self.render_budget_row(
                BudgetKey {
                    scope: BudgetScope::Project,
                    id: project.id,
                },
                project.name.clone(),
                None,
                None,
                cx,
            ));
        }
        panel.into_any_element()
    }
    fn render_budget_row(
        &self,
        key: BudgetKey,
        name: String,
        state: Option<String>,
        control: Option<Stateful<Div>>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.board;
        let status = ui
            .board
            .budgets
            .iter()
            .find(|status| (status.scope, status.id) == (key.scope, key.id));
        let id = key.id;
        let line = |text: String, color: Hsla| {
            div()
                .text_size(sp(12.0))
                .text_color(color)
                .child(SharedString::from(text))
        };
        let mut row = div()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .child(
                div()
                    .text_size(sp(13.0))
                    .text_color(theme.text)
                    .child(SharedString::from(name)),
            )
            .children(state.map(|state| line(state, theme.text_secondary)));
        if let Some(status) = status {
            let percent = status.percent().unwrap_or(0);
            let (text, color) = if status.stops() {
                ("Used up. New work is paused".to_owned(), theme.danger)
            } else if percent >= 100 {
                (
                    "Used up. You allowed more this month".to_owned(),
                    theme.warning,
                )
            } else if status.warns() {
                (format!("{percent}% used"), theme.warning)
            } else {
                (format!("{percent}% used"), theme.text_secondary)
            };
            row = row
                .child(line(usage_text(status), theme.text_secondary))
                .child(line(text, color));
        }
        let mut actions = div().flex().flex_wrap().gap(px(8.0)).children(control);
        if ui.budget != Some(key) {
            actions = actions.child(self.control_button(
                format!("budget-edit-{id}"),
                if status.is_some() {
                    "Change budget"
                } else {
                    "Set budget"
                },
                cx,
                move |this, _, cx| this.open_budget(key, cx),
            ));
        }
        if let Some(status) = status
            && status.percent().is_some_and(|percent| percent >= 100)
        {
            let allow = !status.overridden;
            actions = actions.child(self.control_button(
                format!("budget-override-{id}"),
                if allow {
                    "Allow more this month"
                } else {
                    "Stop at the limit again"
                },
                cx,
                move |this, _, cx| {
                    this.board_request(
                        Rpc::OverrideWorkBudget {
                            scope: key.scope,
                            id: key.id,
                            allow,
                        },
                        false,
                        cx,
                    )
                },
            ));
        }
        row = row.child(actions);
        if ui.budget == Some(key) {
            for (index, label) in ["Tokens a month", "Minutes a month", "Runs a month"]
                .into_iter()
                .enumerate()
            {
                row = row.child(line(label.into(), theme.text_tertiary)).child(
                    TextField::new(
                        SharedString::from(format!("budget-{index}-{id}")),
                        ui.limits[index].clone(),
                    )
                    .w_full(),
                );
            }
            row = row.child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(self.control_button(
                        format!("budget-save-{id}"),
                        "Save budget",
                        cx,
                        move |this, _, cx| this.save_budget(key, cx),
                    ))
                    .child(self.control_button(
                        format!("budget-cancel-{id}"),
                        "Cancel",
                        cx,
                        |this, _, cx| {
                            this.control_ui.board.budget = None;
                            cx.notify();
                        },
                    )),
            );
        }
        row
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(number: u32, project: Uuid, state: BoardState) -> BoardTask {
        BoardTask {
            id: Uuid::from_u128(u128::from(number)),
            number,
            project_id: project,
            goal_id: None,
            parent_id: None,
            title: format!("Task {number}"),
            detail: String::new(),
            state,
            owner: None,
            thread: None,
            note: Some("Tests pass".into()),
            revision: 1,
            created_at: 1,
            updated_at: u64::from(number),
        }
    }

    #[test]
    fn columns_follow_the_filters_and_put_fresh_results_first() {
        let (project, other, goal) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let mut child = task(4, project, BoardState::Done);
        child.parent_id = Some(Uuid::from_u128(1));
        let mut parent = task(1, project, BoardState::Backlog);
        parent.goal_id = Some(goal);
        let board = Board {
            goals: vec![Goal {
                id: goal,
                project_id: project,
                title: "Ship".into(),
                detail: String::new(),
                done: false,
                created_at: 1,
            }],
            tasks: vec![
                parent,
                task(2, project, BoardState::Review),
                task(3, project, BoardState::Review),
                child,
                task(5, other, BoardState::Backlog),
            ],
            ..Default::default()
        };
        let build =
            |project, goal| columns(&board, project, goal, |_| "You".into(), |_| "Site".into());
        let all = build(None, None);
        assert_eq!(all[0].0, 2);
        let first = &all[0].1[0];
        assert_eq!(first.detail, "#1 · You · Site · Ship");
        assert_eq!(first.subtasks, Some((1, 1)));
        assert_eq!(first.note, None, "a note belongs to work that came back");
        let review: Vec<_> = all[4].1.iter().map(|card| card.title.as_str()).collect();
        assert_eq!(review, ["Task 3", "Task 2"]);
        assert_eq!(all[4].1[0].note.as_deref(), Some("Tests pass"));
        assert_eq!(build(Some(project), None)[0].0, 1);
        assert_eq!(build(None, Some(goal))[4].0, 0);
    }

    #[test]
    fn limits_read_like_people_write_them_and_unknown_use_is_said_aloud() {
        assert_eq!(read_limit(" 1,000 000 "), Ok(Some(1_000_000)));
        assert_eq!(read_limit(""), Ok(None));
        assert!(read_limit("0").is_err() && read_limit("lots").is_err());
        let status = WorkBudgetStatus {
            scope: BudgetScope::Agent,
            id: Uuid::nil(),
            budget: WorkBudget {
                tokens: Some(2_000_000),
                minutes: None,
                runs: Some(40),
            },
            usage: WorkUsage {
                tokens: 500_000,
                unknown_runs: 1,
                minutes: 9,
                runs: 12,
            },
            overridden: false,
        };
        assert_eq!(
            usage_text(&status),
            "500.0k of 2.0M tokens · 12 of 40 runs · tokens unknown for 1 run"
        );
    }
}
