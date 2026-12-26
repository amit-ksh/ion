//! Chats in tabs, and two of them side by side.
//!
//! [`Waku`] holds the view of one chat: its message box, scroll position,
//! disclosures and selection. Beside another chat, that is the side in use and
//! the other side's view is parked here. Drawing the parked side, or an event
//! for the chat on it, swaps the two for that moment (see [`Waku::on_side`]),
//! so everything written for one open chat works for both.
use super::sidebar::localized_session_title;
use super::*;
use crate::ui::ActivationExt;

/// Below this a chat is too narrow to read, so only the side in use shows.
const SIDE_MIN_WIDTH: f32 = 360.0;
const TAB_WIDTH: f32 = 190.0;
/// Closed tabs worth remembering.
const REOPEN_LIMIT: usize = 20;

/// Where the next chat to open goes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Placement {
    #[default]
    InPlace,
    /// Whichever it is, in a tab of its own.
    NewTab,
    /// Only this one, in a tab of its own.
    NewTabFor(Uuid),
}

/// The tabs of one side, in the order they are drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Tabs {
    open: Vec<Uuid>,
    closed: Vec<Uuid>,
}
impl Tabs {
    /// Make room for `next` where `current` was, as following a link does, or
    /// right after it in a tab of its own.
    fn show(&mut self, current: Option<Uuid>, next: Uuid, new_tab: bool) {
        if self.open.contains(&next) {
            return;
        }
        let at = current.and_then(|id| self.open.iter().position(|open| *open == id));
        match at {
            Some(at) if new_tab => self.open.insert(at + 1, next),
            Some(at) => self.open[at] = next,
            None => self.open.push(next),
        }
    }
    /// The tab to look at once `id` is gone: the next one, or the one before.
    fn neighbour(&self, id: Uuid) -> Option<Uuid> {
        let at = self.open.iter().position(|open| *open == id)?;
        self.open
            .get(at + 1)
            .or_else(|| at.checked_sub(1).and_then(|at| self.open.get(at)))
            .copied()
    }
    fn close(&mut self, id: Uuid) {
        let before = self.open.len();
        self.open.retain(|open| *open != id);
        if self.open.len() != before {
            self.closed.retain(|closed| *closed != id);
            self.closed.push(id);
            if self.closed.len() > REOPEN_LIMIT {
                self.closed.remove(0);
            }
        }
    }
    /// Put a tab before another one, or last.
    fn place(&mut self, id: Uuid, before: Option<Uuid>) {
        if before == Some(id) {
            return;
        }
        self.open.retain(|open| *open != id);
        let at = before
            .and_then(|before| self.open.iter().position(|open| *open == before))
            .unwrap_or(self.open.len());
        self.open.insert(at, id);
    }
    fn step(&self, current: Option<Uuid>, forward: bool) -> Option<Uuid> {
        let count = self.open.len();
        let at = self.open.iter().position(|open| Some(*open) == current)?;
        let next = if forward { at + 1 } else { at + count - 1 } % count;
        (next != at).then(|| self.open[next])
    }
}

/// Everything that belongs to the view of one chat, named as in [`Waku`].
struct ChatSide {
    selected_session: Option<Uuid>,
    selected_project: Option<Uuid>,
    tabs: Tabs,
    pending_session_activation: Option<PendingSessionActivation>,
    session_navigation: SessionNavigation,
    composer: Entity<ComposerInput>,
    composer_attachments: Vec<ComposerAttachment>,
    composer_autocomplete: autocomplete::AutocompleteUi,
    user_input_answer: Entity<TextInput>,
    slash_command_index: Rc<Vec<SlashCommand>>,
    slash_command_index_key: Option<(ProviderKind, PathBuf, Option<String>)>,
    slash_command_index_loading: bool,
    mention_file_index: Rc<Vec<FileEntry>>,
    mention_file_index_path: Option<PathBuf>,
    mention_file_index_loading: bool,
    visible_branch_snapshot: Option<(PathBuf, BranchSnapshot)>,
    activities_expanded: HashMap<usize, bool>,
    expanded_activity_items: HashMap<Uuid, bool>,
    expanded_turns: HashSet<Uuid>,
    expanded_changed_files: HashSet<Uuid>,
    transcript_control_focuses: RefCell<HashMap<String, FocusHandle>>,
    message_edit: Option<MessageEdit>,
    transcript_rows: ListState,
    anchored_transcript_rows: ListState,
    transcript_row_kinds: RefCell<Vec<TranscriptRowKind>>,
    transcript_row_kinds_fingerprint: Cell<Option<u64>>,
    transcript_navigation_turns: RefCell<Rc<Vec<TranscriptNavigationTurn>>>,
    transcript_navigation_turns_fingerprint: Cell<Option<u64>>,
    assistant_footer_cache: RefCell<HashMap<usize, (Option<SharedString>, Option<u64>)>>,
    assistant_footer_fingerprint: Cell<Option<u64>>,
    hovered_response_row: Option<(Uuid, TranscriptRowKind)>,
    checkpoint_ref_prefetch: Cell<Option<(Uuid, u64)>>,
    transcript_anchor: Cell<Option<TranscriptAnchor>>,
    transcript_anchor_end_space: Rc<Cell<Pixels>>,
    transcript_anchor_following: Rc<Cell<bool>>,
    transcript_tail_recheck: Rc<Cell<bool>>,
    transcript_is_scrolled: Rc<Cell<bool>>,
    transcript_scroll_to_bottom_visible: Cell<bool>,
    transcript_scrollbar_dragging: Cell<bool>,
    transcript_layout_width: Cell<Pixels>,
    user_message_viewports: RefCell<HashMap<Uuid, UserMessageScrollViewport>>,
    activity_markdown: RefCell<HashMap<Uuid, MarkdownView>>,
    reasoning_window_starts: RefCell<HashMap<Uuid, usize>>,
    activity_scroll_viewports: RefCell<HashMap<Uuid, ActivityScrollViewport>>,
    activity_diffs: RefCell<HashMap<Uuid, Rc<activity_diff::Diff>>>,
    activity_diff_viewports: RefCell<HashMap<Uuid, ActivityScrollViewport>>,
    transcript_selection: TranscriptSelection,
    transcript_focus: FocusHandle,
    transcript_search: Option<transcript_search::TranscriptSearch>,
    transcript_scrollbar: Rc<ScrollbarState>,
    menus: RefCell<HashMap<SharedString, ContextMenuHandle>>,
    navigation_rail: Entity<ConversationNavigationRail>,
    navigation_rail_reset_generation: Cell<u64>,
}

/// The lists a chat is drawn through, and what their scrolling reports.
pub(super) struct TranscriptLists {
    pub rows: ListState,
    pub anchored: ListState,
    pub is_scrolled: Rc<Cell<bool>>,
    pub following: Rc<Cell<bool>>,
    pub tail_recheck: Rc<Cell<bool>>,
}
impl TranscriptLists {
    pub fn new() -> Self {
        let lists = Self {
            rows: ListState::new(0, ListAlignment::Bottom, px(2048.0)),
            anchored: ListState::new(0, ListAlignment::Top, px(2048.0)),
            is_scrolled: Rc::default(),
            following: Rc::default(),
            tail_recheck: Rc::default(),
        };
        // A wheel scroll drops tail following and asks the next measured frame
        // whether it landed back on the tail. GPUI re-engages its own tail pin
        // when a bottom-aligned list reaches the end — it represents that end
        // as no logical offset — but a turn renders through the top-aligned
        // anchored list, whose end is an ordinary offset, so only this can.
        for list in [&lists.rows, &lists.anchored] {
            let (is_scrolled, following, tail_recheck) = (
                lists.is_scrolled.clone(),
                lists.following.clone(),
                lists.tail_recheck.clone(),
            );
            list.set_scroll_handler(move |event, window, _| {
                is_scrolled.set(event.is_scrolled);
                following.set(false);
                tail_recheck.set(true);
                window.refresh();
            });
        }
        lists
    }
}

pub(super) struct Sides {
    /// The side whose view [`Waku`] holds now: 0 on the left, 1 on the right.
    active: usize,
    /// The side the user works in. It differs from `active` only while the
    /// parked side is being drawn or brought up to date.
    in_use: usize,
    /// Whether two chats are open beside each other.
    split: bool,
    /// How much of the width the left side takes.
    pub(super) share: f32,
    placement: Placement,
    parked: Box<ChatSide>,
}
impl Sides {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        let lists = TranscriptLists::new();
        let parked = ChatSide {
            selected_session: None,
            selected_project: None,
            tabs: Tabs::default(),
            pending_session_activation: None,
            session_navigation: SessionNavigation::default(),
            composer: cx.new(|cx| {
                let mut input = ComposerInput::new(window, cx).padding_x(px(14.0), cx);
                input.set_placeholder(tr!("input.composer_placeholder"), cx);
                input
            }),
            composer_attachments: Vec::new(),
            composer_autocomplete: autocomplete::AutocompleteUi::new(),
            user_input_answer: cx.new(|cx| {
                TextInput::new(window, cx).placeholder(tr!("user_input.other_placeholder"))
            }),
            slash_command_index: Rc::default(),
            slash_command_index_key: None,
            slash_command_index_loading: false,
            mention_file_index: Rc::default(),
            mention_file_index_path: None,
            mention_file_index_loading: false,
            visible_branch_snapshot: None,
            activities_expanded: HashMap::new(),
            expanded_activity_items: HashMap::new(),
            expanded_turns: HashSet::new(),
            expanded_changed_files: HashSet::new(),
            transcript_control_focuses: RefCell::default(),
            message_edit: None,
            transcript_rows: lists.rows,
            anchored_transcript_rows: lists.anchored,
            transcript_row_kinds: RefCell::default(),
            transcript_row_kinds_fingerprint: Cell::new(None),
            transcript_navigation_turns: RefCell::default(),
            transcript_navigation_turns_fingerprint: Cell::new(None),
            assistant_footer_cache: RefCell::default(),
            assistant_footer_fingerprint: Cell::new(None),
            hovered_response_row: None,
            checkpoint_ref_prefetch: Cell::new(None),
            transcript_anchor: Cell::new(None),
            transcript_anchor_end_space: Rc::new(Cell::new(Pixels::ZERO)),
            transcript_anchor_following: lists.following,
            transcript_tail_recheck: lists.tail_recheck,
            transcript_is_scrolled: lists.is_scrolled,
            transcript_scroll_to_bottom_visible: Cell::new(false),
            transcript_scrollbar_dragging: Cell::new(false),
            transcript_layout_width: Cell::new(Pixels::ZERO),
            user_message_viewports: RefCell::default(),
            activity_markdown: RefCell::default(),
            reasoning_window_starts: RefCell::default(),
            activity_scroll_viewports: RefCell::default(),
            activity_diffs: RefCell::default(),
            activity_diff_viewports: RefCell::default(),
            transcript_selection: TranscriptSelection::default(),
            transcript_focus: cx.focus_handle(),
            transcript_search: None,
            transcript_scrollbar: ScrollbarState::new(),
            menus: RefCell::default(),
            navigation_rail: cx.new(|_| ConversationNavigationRail::new()),
            navigation_rail_reset_generation: Cell::new(0),
        };
        Self {
            active: 0,
            in_use: 0,
            split: false,
            share: 0.5,
            placement: Placement::InPlace,
            parked: Box::new(parked),
        }
    }
    pub(super) fn parked_composer(&self) -> &Entity<ComposerInput> {
        &self.parked.composer
    }
    pub(super) fn parked_answer(&self) -> &Entity<TextInput> {
        &self.parked.user_input_answer
    }
    pub(super) fn parked_rail(&self) -> &Entity<ConversationNavigationRail> {
        &self.parked.navigation_rail
    }
    pub(super) fn is_split(&self) -> bool {
        self.split
    }
}

/// A tab on its way to another place.
#[derive(Clone)]
struct DraggedTab {
    id: Uuid,
    title: SharedString,
}
impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::current(cx);
        div()
            .max_w(px(TAB_WIDTH))
            .px(px(10.0))
            .py(px(5.0))
            .rounded(radius::SMALL)
            .border_1()
            .border_color(theme.border_strong)
            .bg(theme.raised)
            .shadow_md()
            .truncate()
            .text_body()
            .text_color(theme.text)
            .child(self.title.clone())
    }
}

impl Waku {
    fn swap_sides(&mut self) {
        macro_rules! swap {
            ($($field:ident),* $(,)?) => {
                $(std::mem::swap(&mut self.$field, &mut self.sides.parked.$field);)*
            };
        }
        std::mem::swap(
            &mut self.state.selected_session,
            &mut self.sides.parked.selected_session,
        );
        std::mem::swap(
            &mut self.state.selected_project,
            &mut self.sides.parked.selected_project,
        );
        swap!(
            tabs,
            pending_session_activation,
            session_navigation,
            composer,
            composer_attachments,
            composer_autocomplete,
            user_input_answer,
            slash_command_index,
            slash_command_index_key,
            slash_command_index_loading,
            mention_file_index,
            mention_file_index_path,
            mention_file_index_loading,
            visible_branch_snapshot,
            activities_expanded,
            expanded_activity_items,
            expanded_turns,
            expanded_changed_files,
            transcript_control_focuses,
            message_edit,
            transcript_rows,
            anchored_transcript_rows,
            transcript_row_kinds,
            transcript_row_kinds_fingerprint,
            transcript_navigation_turns,
            transcript_navigation_turns_fingerprint,
            assistant_footer_cache,
            assistant_footer_fingerprint,
            hovered_response_row,
            checkpoint_ref_prefetch,
            transcript_anchor,
            transcript_anchor_end_space,
            transcript_anchor_following,
            transcript_tail_recheck,
            transcript_is_scrolled,
            transcript_scroll_to_bottom_visible,
            transcript_scrollbar_dragging,
            transcript_layout_width,
            user_message_viewports,
            activity_markdown,
            reasoning_window_starts,
            activity_scroll_viewports,
            activity_diffs,
            activity_diff_viewports,
            transcript_selection,
            transcript_focus,
            transcript_search,
            transcript_scrollbar,
            menus,
            navigation_rail,
            navigation_rail_reset_generation,
        );
        self.sides.active = 1 - self.sides.active;
    }

    pub(super) fn active_side(&self) -> usize {
        self.sides.active
    }

    /// Do something as if `side` were the one in use.
    pub(super) fn on_side<R>(&mut self, side: usize, work: impl FnOnce(&mut Self) -> R) -> R {
        if side == self.sides.active {
            return work(self);
        }
        self.swap_sides();
        let result = work(self);
        self.swap_sides();
        result
    }

    /// The task open on the side not in use.
    pub(super) fn task_beside(&self) -> Option<Uuid> {
        self.sides
            .split
            .then_some(self.sides.parked.selected_session)
            .flatten()
    }

    /// The other side asked for this task and was left before it was read.
    pub(super) fn pending_beside(&self, id: Uuid) -> bool {
        self.sides.split
            && self
                .sides
                .parked
                .pending_session_activation
                .is_some_and(|pending| pending.session_id == id)
    }

    /// Whether a task is on screen, on either side.
    pub(super) fn task_is_open(&self, id: Uuid) -> bool {
        self.state.selected_session == Some(id) || self.task_beside() == Some(id)
    }

    /// Do something on the side that shows this task, or else the one in use.
    pub(super) fn on_side_of<R>(&mut self, id: Uuid, work: impl FnOnce(&mut Self) -> R) -> R {
        let side = if self.state.selected_session != Some(id) && self.task_beside() == Some(id) {
            1 - self.sides.active
        } else {
            self.sides.active
        };
        self.on_side(side, work)
    }

    /// Clicking or typing on a side puts it in use.
    pub(super) fn activate_side(&mut self, side: usize, cx: &mut Context<Self>) {
        if !self.sides.split || side == self.sides.active {
            return;
        }
        self.capture_and_save_current_composer_draft(cx);
        self.store_selected_right_panel_state();
        let panel = self.right_panel_visible;
        self.swap_sides();
        self.sides.in_use = self.sides.active;
        if let Some(id) = self.state.selected_session {
            self.task_switcher.record_access(id);
            self.restore_right_panel_state(id, cx);
            // The panel follows the chat in use, but never opens or closes
            // under the pointer because of a click on the other chat.
            if self.right_panel_visible != panel {
                self.right_panel_visible = panel;
                self.state.right_panel_visible = panel;
            }
        }
        if let Some(project) = self.state.selected_project {
            self.state.use_project_profile(project);
        }
        self.track_attention();
        self.refresh_selected_branch_snapshot(cx);
        self.refresh_composer_sources(cx);
        cx.notify();
    }

    /// Typing reaches a message box by keyboard too.
    pub(super) fn use_side_of_composer(
        &mut self,
        composer: &Entity<ComposerInput>,
        cx: &mut Context<Self>,
    ) {
        if *composer != self.composer {
            self.activate_side(1 - self.sides.active, cx);
        }
    }
    pub(super) fn use_side_of_answer(
        &mut self,
        answer: &Entity<TextInput>,
        cx: &mut Context<Self>,
    ) {
        if *answer != self.user_input_answer {
            self.activate_side(1 - self.sides.active, cx);
        }
    }

    /// Go to the side that already has this task in a tab, so one task is
    /// never open twice.
    pub(super) fn use_side_with_tab(&mut self, id: Uuid, cx: &mut Context<Self>) -> bool {
        let there = self.sides.split
            && !self.tabs.open.contains(&id)
            && self.sides.parked.tabs.open.contains(&id);
        if there {
            self.sides.placement = Placement::InPlace;
            self.activate_side(1 - self.sides.active, cx);
        }
        there
    }

    /// Keep the tabs in step with the task that has just been opened.
    pub(super) fn show_tab(&mut self, previous: Option<Uuid>, id: Uuid) {
        let new_tab = match std::mem::take(&mut self.sides.placement) {
            Placement::InPlace => false,
            Placement::NewTab => true,
            Placement::NewTabFor(wanted) => wanted == id,
        };
        self.tabs.show(previous, id, new_tab);
    }

    pub(super) fn open_in_new_tab(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.sides.placement = Placement::NewTabFor(id);
        self.select_session(id, cx);
    }

    pub(super) fn new_tab_action(
        &mut self,
        _: &NewTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_page = None;
        if self
            .selected_session()
            .is_some_and(AgentSession::has_started)
        {
            self.sides.placement = Placement::NewTab;
        }
        self.new_session_action(&NewSession, window, cx);
    }

    /// Close a tab. False when it is the only chat there is.
    pub(super) fn close_tab(&mut self, id: Uuid, cx: &mut Context<Self>) -> bool {
        if !self.tabs.open.contains(&id) {
            if self.sides.split && self.sides.parked.tabs.open.contains(&id) {
                self.activate_side(1 - self.sides.active, cx);
                return self.close_tab(id, cx);
            }
            return false;
        }
        if self.state.selected_session != Some(id) {
            self.tabs.close(id);
            self.save();
            cx.notify();
            return true;
        }
        let Some(next) = self.tabs.neighbour(id) else {
            if !self.sides.split {
                return false;
            }
            self.tabs.close(id);
            self.close_side(self.sides.active, cx);
            return true;
        };
        self.select_session(next, cx);
        self.tabs.close(id);
        self.save();
        true
    }

    /// The close shortcut: the tab in use, when there is more than one chat.
    pub(super) fn close_tab_in_use(&mut self, cx: &mut Context<Self>) -> bool {
        if self.control_ui.page.is_some() || (self.tabs.open.len() < 2 && !self.sides.split) {
            return false;
        }
        self.state
            .selected_session
            .is_some_and(|id| self.close_tab(id, cx))
    }

    pub(super) fn reopen_tab_action(
        &mut self,
        _: &ReopenTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        while let Some(id) = self.tabs.closed.pop() {
            if self.state.sessions.iter().any(|session| session.id == id) {
                self.open_in_new_tab(id, cx);
                return;
            }
        }
    }

    fn step_tab(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.tabs.step(self.state.selected_session, forward) {
            self.select_session(id, cx);
        }
    }
    pub(super) fn next_tab_action(&mut self, _: &NextTab, _: &mut Window, cx: &mut Context<Self>) {
        self.step_tab(true, cx);
    }
    pub(super) fn previous_tab_action(
        &mut self,
        _: &PreviousTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_tab(false, cx);
    }

    /// Open a second chat beside this one: the given task, or a new one.
    pub(super) fn open_beside(&mut self, task: Option<Uuid>, cx: &mut Context<Self>) {
        self.settings_page = None;
        self.control_ui.page = None;
        if self.sides.split {
            if let Some(id) = task {
                self.move_tab(id, 1 - self.sides.active, None, cx);
            }
            return;
        }
        let current = self.state.selected_session;
        let blank = self
            .selected_session()
            .is_none_or(|session| !session.has_started());
        // One unsent task per project, so beside an empty chat goes the task
        // you were in before it.
        let task = task.filter(|id| Some(*id) != current).or_else(|| {
            blank
                .then(|| {
                    self.state
                        .sessions
                        .iter()
                        .filter(|session| session.has_started())
                        .max_by_key(|session| session.last_reply_at.unwrap_or(session.created_at))
                        .map(|session| session.id)
                })
                .flatten()
        });
        if task.is_none() && blank {
            self.show_toast(tr!("tabs.nothing_beside"));
            cx.notify();
            return;
        }
        let project = self.state.selected_project;
        let provider = self.state.last_provider;
        // Whatever goes beside leaves the tabs here. That includes the unsent
        // task a new one would reuse.
        let moved = task.or_else(|| {
            self.state
                .sessions
                .iter()
                .find(|session| Some(session.project_id) == project && !session.has_started())
                .map(|session| session.id)
        });
        self.tabs.open.retain(|open| Some(*open) != moved);
        self.sides.parked.tabs = Tabs::default();
        self.sides.parked.selected_session = None;
        self.sides.parked.selected_project = project;
        self.sides.split = true;
        self.activate_side(1 - self.sides.active, cx);
        match (task, project) {
            (Some(id), _) => self.select_session(id, cx),
            (None, Some(project)) => self.create_session_for(project, provider, cx),
            (None, None) => self.close_side(self.sides.active, cx),
        }
    }

    pub(super) fn toggle_split_action(
        &mut self,
        _: &ToggleSplit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sides.split {
            // Nothing is lost: the other side's chats become tabs here.
            let theirs = std::mem::take(&mut self.sides.parked.tabs.open);
            self.close_side(1 - self.sides.active, cx);
            for id in theirs {
                if self
                    .state
                    .sessions
                    .iter()
                    .any(|s| s.id == id && s.has_started())
                {
                    self.tabs.place(id, None);
                }
            }
            self.save();
        } else {
            self.open_beside(None, cx);
        }
        let focus = self.composer_focus(cx);
        window.focus(&focus, cx);
    }

    pub(super) fn switch_side_action(
        &mut self,
        _: &SwitchSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sides.split {
            self.activate_side(1 - self.sides.active, cx);
            let focus = self.composer_focus(cx);
            window.focus(&focus, cx);
        }
    }

    /// Leave the other side with the whole width.
    fn close_side(&mut self, side: usize, cx: &mut Context<Self>) {
        if !self.sides.split {
            return;
        }
        if side == self.sides.active {
            self.activate_side(1 - side, cx);
        }
        self.sides.split = false;
        self.sides.active = 0;
        self.sides.in_use = 0;
        let parked = &mut self.sides.parked;
        parked.selected_session = None;
        parked.pending_session_activation = None;
        parked.tabs = Tabs::default();
        self.save();
        cx.notify();
    }

    /// Put a tab somewhere else, on this side or the other.
    fn move_tab(
        &mut self,
        id: Uuid,
        mut side: usize,
        before: Option<Uuid>,
        cx: &mut Context<Self>,
    ) {
        let here = self.on_side(side, |this| this.tabs.open.contains(&id));
        if !here {
            // The side it leaves shows its next tab, or closes with its last.
            let from = 1 - side;
            let open_there = self.on_side(from, |this| {
                (this.state.selected_session == Some(id)).then(|| this.tabs.neighbour(id))
            });
            match open_there {
                Some(Some(next)) => {
                    self.activate_side(from, cx);
                    self.select_session(next, cx);
                }
                Some(None) => {
                    self.close_side(from, cx);
                    side = self.sides.active;
                }
                None => {}
            }
            if self.sides.split {
                self.on_side(from, |this| this.tabs.open.retain(|open| *open != id));
                self.activate_side(side, cx);
            }
            self.open_in_new_tab(id, cx);
        }
        self.on_side(side, |this| this.tabs.place(id, before));
        self.save();
        cx.notify();
    }

    /// Drop tabs whose task is gone, and close a side left with nothing.
    pub(super) fn prune_tabs(&mut self, cx: &mut Context<Self>) {
        let tasks: HashSet<Uuid> = self.state.sessions.iter().map(|s| s.id).collect();
        for tabs in [&mut self.tabs, &mut self.sides.parked.tabs] {
            tabs.open.retain(|id| tasks.contains(id));
            tabs.closed.retain(|id| tasks.contains(id));
        }
        let gone = |id: Option<Uuid>| id.is_none_or(|id| !tasks.contains(&id));
        if self.sides.split && gone(self.sides.parked.selected_session) {
            let side = 1 - self.sides.active;
            match self.sides.parked.tabs.open.first().copied() {
                Some(next) => {
                    self.on_side(side, |this| {
                        this.state.selected_session = Some(next);
                        this.show_side_afresh(cx);
                    });
                }
                None => self.close_side(side, cx),
            }
        }
    }

    /// The tab to fall back to when the task in use is removed.
    pub(super) fn tab_after(&self, id: Uuid) -> Option<Uuid> {
        self.tabs
            .neighbour(id)
            .filter(|next| self.state.sessions.iter().any(|s| s.id == *next))
    }

    /// Fill a side from its task, which may still have to be read.
    fn show_side_afresh(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.state.selected_session else {
            return;
        };
        self.state.selected_project = self.selected_session().map(|session| session.project_id);
        self.restore_selected_composer_draft(cx);
        self.reset_visible_state();
        self.reset_transcript_rows(self.transcript_row_count());
        self.ensure_session_loaded(id, cx);
        if self
            .selected_session()
            .is_some_and(AgentSession::has_started)
        {
            self.start_runtime_attachment(id, cx);
        }
    }

    pub(super) fn saved_tabs(&self) -> waku_client::persistence::OpenTabs {
        let started = |id: &Uuid| {
            self.state
                .sessions
                .iter()
                .any(|session| session.id == *id && session.has_started())
        };
        let side = |tabs: &Tabs, selected: Option<Uuid>| waku_client::persistence::OpenSide {
            tabs: tabs.open.iter().filter(|id| started(id)).copied().collect(),
            selected: selected.filter(|id| started(id)),
        };
        waku_client::persistence::OpenTabs {
            here: side(&self.tabs, self.state.selected_session),
            beside: self
                .sides
                .split
                .then(|| side(&self.sides.parked.tabs, self.sides.parked.selected_session))
                .filter(|side| side.selected.is_some()),
            left: self.sides.active == 0,
            share: self.sides.share,
        }
    }

    /// Bring back the tabs of last time.
    pub(super) fn restore_tabs(&mut self, cx: &mut Context<Self>) {
        let saved = self.state.open_tabs.clone();
        let known: HashSet<Uuid> = self
            .state
            .sessions
            .iter()
            .filter(|session| session.has_started())
            .map(|session| session.id)
            .collect();
        let keep = |tabs: Vec<Uuid>| -> Vec<Uuid> {
            tabs.into_iter().filter(|id| known.contains(id)).collect()
        };
        self.tabs.open = keep(saved.here.tabs);
        if let Some(id) = self.state.selected_session {
            self.tabs.show(None, id, true);
        }
        self.sides.share = saved.share.clamp(0.2, 0.8);
        let Some(beside) = saved.beside else { return };
        let Some(selected) = beside
            .selected
            .filter(|id| known.contains(id) && Some(*id) != self.state.selected_session)
        else {
            return;
        };
        let here = self.tabs.open.clone();
        self.sides.split = true;
        self.sides.active = usize::from(!saved.left);
        self.sides.in_use = self.sides.active;
        self.on_side(usize::from(saved.left), |this| {
            this.tabs.open = keep(beside.tabs);
            this.tabs.open.retain(|id| !here.contains(id));
            this.tabs.show(None, selected, true);
            this.state.selected_session = Some(selected);
            this.show_side_afresh(cx);
        });
    }

    /// Whether both chats fit in the width between the panels.
    pub(super) fn split_fits(&self, width: f32) -> bool {
        self.sides.split && width >= SIDE_MIN_WIDTH * 2.0
    }

    /// The part of the width between the panels that the side being drawn has.
    pub(super) fn side_width(&self, width: f32) -> f32 {
        if !self.split_fits(width) {
            return width;
        }
        let left = self.left_side_width(width);
        if self.sides.active == 0 {
            left
        } else {
            width - left
        }
    }
    pub(super) fn left_side_width(&self, width: f32) -> f32 {
        (width * self.sides.share).clamp(SIDE_MIN_WIDTH, width - SIDE_MIN_WIDTH)
    }

    /// The header shows tabs in place of the title once there is a choice.
    pub(super) fn tabs_in_header(&self) -> bool {
        self.control_ui.page.is_none()
            && !self.state.focus_mode
            && !self.sides.split
            && self.tabs.open.len() > 1
    }

    /// The tabs of the side being drawn.
    pub(super) fn render_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let side = self.sides.active;
        let scroll = SharedString::from(format!("chat-tabs-{side}"));
        div()
            .id(scroll)
            .min_w_0()
            .flex_shrink(1.0)
            .flex()
            .items_center()
            .gap(px(2.0))
            .overflow_x_scroll()
            .children(
                self.tabs
                    .open
                    .iter()
                    .filter_map(|id| self.render_tab(*id, side, cx)),
            )
            .child(
                div()
                    .id("new-tab")
                    .tab_index(0)
                    .size(px(28.0))
                    .flex_none()
                    .rounded(radius::SMALL)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_default()
                    .hover(|style| style.bg(theme.overlay))
                    .focus_visible(|style| style.border_1().border_color(theme.accent))
                    .tooltip(Tooltip::text(tr!(
                        "tabs.new_hint",
                        shortcut = crate::platform::primary_shortcut("⌘T", "Ctrl+T")
                    )))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_activation(cx, move |this, window, cx| {
                        this.activate_side(side, cx);
                        this.new_tab_action(&NewTab, window, cx);
                    })
                    .child(icon("icons/plus.svg", 13.0, theme.text_tertiary)),
            )
            .into_any_element()
    }

    fn render_tab(&self, id: Uuid, side: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.state.sessions.iter().find(|s| s.id == id)?;
        let theme = Theme::current(cx);
        let title = SharedString::from(localized_session_title(session));
        let shown = self.state.selected_session == Some(id);
        let mark = match session.status {
            SessionStatus::Connecting | SessionStatus::Working => Some(
                motion::spin_slow(icon(
                    "icons/loader-circle.svg",
                    12.0,
                    status_color(&theme, session.status),
                ))
                .into_any_element(),
            ),
            SessionStatus::Waiting => {
                Some(icon("icons/alert.svg", 12.0, theme.warning).into_any_element())
            }
            _ if self.has_finished_unseen(id) => Some(
                div()
                    .size(px(6.0))
                    .flex_none()
                    .rounded_full()
                    .bg(theme.success)
                    .into_any_element(),
            ),
            _ => None,
        };
        let group = SharedString::from(format!("chat-tab-{id}"));
        let menu = self.menu_handle(format!("chat-tab-{id}"), cx);
        let weak = cx.entity().downgrade();
        let split = self.sides.split;
        let in_use = split && shown && self.sides.in_use == side;
        let several = self.tabs.open.len() > 1;
        let dragged = DraggedTab {
            id,
            title: title.clone(),
        };
        let tab = div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .track_focus(menu.trigger_focus_handle())
            .tab_index(0)
            .w(px(TAB_WIDTH))
            .min_w(px(96.0))
            .flex_shrink(1.0)
            .h(px(28.0))
            .pl(px(10.0))
            .pr(px(4.0))
            .rounded(radius::SMALL)
            .border_1()
            .border_color(gpui::transparent_black())
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_default()
            .text_body()
            .text_color(if shown {
                theme.text
            } else {
                theme.text_secondary
            })
            .when(shown, |tab| tab.bg(theme.overlay_strong))
            .when(!shown, |tab| tab.hover(|style| style.bg(theme.overlay)))
            .focus_visible(|style| style.border_color(theme.accent))
            .tooltip(Tooltip::text(title.clone()))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_tab(id, cx);
                }),
            )
            .on_activation(cx, move |this, window, cx| {
                this.activate_side(side, cx);
                this.select_session(id, cx);
                let focus = this.composer_focus(cx);
                window.focus(&focus, cx);
            })
            .on_drag(dragged, |tab, _, _, cx| cx.new(|_| tab.clone()))
            .drag_over::<DraggedTab>({
                let accent = theme.accent;
                move |style, _, _, _| style.border_color(accent)
            })
            .on_drop(cx.listener(move |this, tab: &DraggedTab, _, cx| {
                this.move_tab(tab.id, side, Some(id), cx);
            }))
            .children(mark)
            .when(in_use, |tab| {
                tab.child(
                    div()
                        .absolute()
                        .left(px(10.0))
                        .right(px(10.0))
                        .bottom_0()
                        .h(px(2.0))
                        .rounded_full()
                        .bg(theme.accent),
                )
            })
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(several || split, |tab| {
                tab.child(
                    div()
                        .id("close-tab")
                        .size(px(18.0))
                        .flex_none()
                        .rounded(radius::MARK)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(!shown, |close| {
                            close
                                .invisible()
                                .group_hover(group, |style| style.visible())
                        })
                        .hover(|style| style.bg(theme.overlay_strong))
                        .tooltip(Tooltip::text(tr!("tabs.close")))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_tab(id, cx);
                        }))
                        .child(icon("icons/x.svg", 11.0, theme.text_tertiary)),
                )
            });
        Some(
            context_menu(
                tab,
                SharedString::from(format!("chat-tab-menu-{id}")),
                &menu,
                move |_| {
                    let item =
                        |label: String, run: fn(&mut Waku, Uuid, usize, &mut Context<Waku>)| {
                            let weak = weak.clone();
                            MenuItem::new(label, move |_, cx| {
                                let _ = weak.update(cx, |this, cx| run(this, id, side, cx));
                            })
                        };
                    let mut items = Vec::new();
                    if split {
                        items.push(item(tr!("tabs.move_across"), |this, id, side, cx| {
                            this.move_tab(id, 1 - side, None, cx)
                        }));
                    } else if several {
                        items.push(item(tr!("tabs.open_beside"), |this, id, _, cx| {
                            if this.state.selected_session == Some(id)
                                && let Some(next) = this.tabs.neighbour(id)
                            {
                                this.select_session(next, cx);
                            }
                            this.open_beside(Some(id), cx)
                        }));
                    }
                    if several || split {
                        items.push(item(tr!("tabs.close"), |this, id, _, cx| {
                            this.close_tab(id, cx);
                        }));
                    }
                    if several {
                        items.push(item(tr!("tabs.close_others"), |this, id, side, cx| {
                            this.activate_side(side, cx);
                            this.select_session(id, cx);
                            for other in this.tabs.open.clone() {
                                if other != id {
                                    this.tabs.close(other);
                                }
                            }
                            this.save();
                        }));
                    }
                    items
                },
            )
            .into_any_element(),
        )
    }

    /// The row above each of two chats.
    pub(super) fn render_side_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let side = self.sides.active;
        div()
            .id("side-header")
            .h(px(36.0))
            .w_full()
            .flex_none()
            .px(px(8.0))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .on_drop(cx.listener(move |this, tab: &DraggedTab, _, cx| {
                this.move_tab(tab.id, side, None, cx);
            }))
            .child(self.render_tabs(cx))
            .into_any_element()
    }

    pub(super) fn render_split_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let split = self.sides.split;
        let shortcut = crate::platform::primary_shortcut("⌘\\", "Ctrl+\\");
        div()
            .id("toggle-split")
            .tab_index(0)
            .size(px(28.0))
            .flex_none()
            .rounded(radius::SMALL)
            .flex()
            .items_center()
            .justify_center()
            .cursor_default()
            .hover(|style| style.bg(theme.overlay))
            .when(split, |button| button.bg(theme.overlay))
            .focus_visible(|style| style.border_1().border_color(theme.accent))
            .tooltip(Tooltip::text(if split {
                tr!("tabs.one_chat_hint", shortcut = shortcut)
            } else {
                tr!("tabs.split_hint", shortcut = shortcut)
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_activation(cx, |this, window, cx| {
                this.toggle_split_action(&ToggleSplit, window, cx)
            })
            .child(icon(
                "icons/columns-2.svg",
                14.0,
                if split {
                    theme.text
                } else {
                    theme.text_tertiary
                },
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(ids: &[Uuid]) -> Tabs {
        Tabs {
            open: ids.to_vec(),
            closed: Vec::new(),
        }
    }

    #[test]
    fn a_task_takes_the_place_of_the_one_in_view_unless_it_gets_its_own_tab() {
        let [a, b, c, d] = std::array::from_fn(|_| Uuid::new_v4());
        let mut open = tabs(&[a, b]);
        open.show(Some(a), c, false);
        assert_eq!(open.open, [c, b]);
        open.show(Some(c), d, true);
        assert_eq!(open.open, [c, d, b]);
        // Already open: the tab is reused and nothing moves.
        open.show(Some(c), b, true);
        assert_eq!(open.open, [c, d, b]);
        let mut empty = Tabs::default();
        empty.show(None, a, false);
        assert_eq!(empty.open, [a]);
    }

    #[test]
    fn closing_moves_on_to_the_next_tab_and_can_be_undone() {
        let [a, b, c] = std::array::from_fn(|_| Uuid::new_v4());
        let mut open = tabs(&[a, b, c]);
        assert_eq!(open.neighbour(b), Some(c));
        assert_eq!(open.neighbour(c), Some(b));
        open.close(c);
        open.close(b);
        assert_eq!((open.open.as_slice(), open.neighbour(a)), (&[a][..], None));
        assert_eq!(open.closed, [c, b]);
        open.close(Uuid::new_v4());
        assert_eq!(open.closed.len(), 2);
    }

    #[test]
    fn tabs_can_be_reordered_and_stepped_through_in_a_circle() {
        let [a, b, c] = std::array::from_fn(|_| Uuid::new_v4());
        let mut open = tabs(&[a, b, c]);
        open.place(c, Some(a));
        assert_eq!(open.open, [c, a, b]);
        open.place(c, None);
        assert_eq!(open.open, [a, b, c]);
        open.place(b, Some(b));
        assert_eq!(open.open, [a, b, c]);
        assert_eq!(open.step(Some(c), true), Some(a));
        assert_eq!(open.step(Some(a), false), Some(c));
        assert_eq!(tabs(&[a]).step(Some(a), true), None);
    }
}
