//! The agency: one product from idea to upkeep, who is working on what, and
//! the few things only you can decide. Everything here is a view of the board
//! and of ordinary conversations, so each part opens where it can be changed.
use super::*;
use crate::ui::mascot::{Mascot, Mood, Shape};
use waku_client::agency::*;
use waku_client::board::{Board, BoardState, BoardTask};

const PAGE_WIDTH: f32 = 1080.0;
const TASKS_SHOWN: usize = 40;

/// Where a product stands when its agency starts.
const STARTS: [(Stage, &str); 3] = [
    (Stage::Idea, "It is an idea"),
    (Stage::Check, "It runs, but only for me"),
    (Stage::Care, "People use it"),
];
const AUTONOMY: [(Autonomy, &str, &str); 3] = [
    (
        Autonomy::EveryStage,
        "At every stage",
        "Leads check the work. You open each new stage.",
    ),
    (
        Autonomy::OnlyCareful,
        "Before it matters",
        "Only before something becomes public, costs money or is hard to undo.",
    ),
    (
        Autonomy::EveryTask,
        "For every result",
        "Nothing is accepted without you.",
    ),
];

pub(in crate::app) struct AgencyUi {
    idea: Entity<TextInput>,
    name: Entity<TextInput>,
    from: usize,
    autonomy: Autonomy,
    /// An existing project to work in, or none for a new one.
    project: Option<Uuid>,
    /// The product on screen; none shows the newest.
    shown: Option<Uuid>,
    /// The stage whose tasks are listed; none follows the product.
    stage: Option<Stage>,
    /// The form is open although there are products already.
    adding: bool,
    starting: bool,
    error: Option<String>,
    /// What you say to an agent that is stuck or whose work goes back.
    answer: Entity<TextInput>,
    answering: Option<Uuid>,
}
impl AgencyUi {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            idea: cx.new(|cx| {
                TextInput::new(window, cx)
                    .multi_line()
                    .auto_height_up_to(px(220.0))
                    .placeholder("An app that keeps trail maps usable without a signal, for people who hike alone…")
            }),
            name: cx.new(|cx| TextInput::new(window, cx).placeholder("A working name, such as Trailhead")),
            from: 0,
            autonomy: Autonomy::default(),
            project: None,
            shown: None,
            stage: None,
            adding: false,
            starting: false,
            error: None,
            answer: cx.new(|cx| {
                TextInput::new(window, cx)
                    .multi_line()
                    .auto_height_up_to(px(140.0))
                    .placeholder("Your answer. They go on with it right away")
            }),
            answering: None,
        }
    }
}

/// What one member of the crew is doing, for the line under their name.
struct Doing {
    mood: Mood,
    line: String,
    /// The conversation it happens in.
    thread: Option<Uuid>,
}
fn doing(agency: &Agency, board: &Board, agent: Uuid, waiting: impl Fn(Uuid) -> bool) -> Doing {
    let review = agency
        .tasks
        .iter()
        .filter(|entry| entry.review.is_some())
        .find_map(|entry| {
            let task = board.tasks.iter().find(|t| t.id == entry.task_id)?;
            (agency.lead_of(task.owner?) == Some(agent)).then_some((task, entry.review))
        });
    if let Some((task, thread)) = review {
        return Doing {
            mood: Mood::Working,
            line: format!("Reviewing #{} {}", task.number, task.title),
            thread,
        };
    }
    let mine = || {
        board
            .tasks
            .iter()
            .filter(|t| t.project_id == agency.project_id && t.owner == Some(agent))
    };
    if let Some(task) = mine().find(|t| t.state == BoardState::Working) {
        let asks = task.thread.is_some_and(&waiting);
        return Doing {
            mood: if asks { Mood::Waiting } else { Mood::Working },
            line: if asks {
                format!("Has a question about #{}", task.number)
            } else {
                format!("#{} {}", task.number, task.title)
            },
            thread: task.thread,
        };
    }
    if board.paused_agents.contains(&agent) || agency.paused {
        return Doing {
            mood: Mood::Asleep,
            line: "Paused".into(),
            thread: None,
        };
    }
    if let Some(task) = mine().find(|t| t.state == BoardState::Blocked) {
        return Doing {
            mood: Mood::Stuck,
            line: format!("Stuck on #{} {}", task.number, task.title),
            thread: task.thread,
        };
    }
    let next = mine().filter(|t| t.state == BoardState::Ready).count();
    Doing {
        mood: Mood::Resting,
        line: match next {
            0 => "Free".into(),
            1 => "1 task waiting".into(),
            count => format!("{count} tasks waiting"),
        },
        thread: None,
    }
}

/// Something only a person can decide.
#[derive(Clone, Debug, PartialEq)]
enum Ask {
    OpenStage(Stage),
    /// A public or paid task may start.
    Allow(Uuid),
    /// A result to accept or send back.
    Accept(Uuid),
    /// An agent cannot go on.
    Unblock(Uuid),
}
fn asks(agency: &Agency, board: &[BoardTask]) -> Vec<Ask> {
    let state = |entry: &AgencyTask| {
        board
            .iter()
            .find(|task| task.id == entry.task_id)
            .map(|task| (task.state, task.owner))
    };
    let mut asks = Vec::new();
    for entry in &agency.tasks {
        if let Some((BoardState::Blocked, _)) = state(entry) {
            asks.push(Ask::Unblock(entry.task_id));
        }
    }
    asks.extend(agency.asks(board).into_iter().map(Ask::Allow));
    for entry in &agency.tasks {
        if let Some((BoardState::Review, owner)) = state(entry) {
            let lead = owner.and_then(|owner| agency.lead_of(owner));
            // The head's own work passes by itself when only careful steps ask.
            let unled = lead.is_none() && agency.autonomy != Autonomy::OnlyCareful;
            if entry.careful || agency.autonomy == Autonomy::EveryTask || unled {
                asks.push(Ask::Accept(entry.task_id));
            }
        }
    }
    if agency.waiting
        && let Some(next) = agency.stage.next()
    {
        asks.push(Ask::OpenStage(next));
    }
    asks
}

/// "claude · opus", or only the harness when it picks its own model.
fn uses(agent: &AgentProfile) -> String {
    let harness = agent.provider.display_name();
    match &agent.model {
        Some(model) => format!("{harness} · {model}"),
        None => harness.to_string(),
    }
}

impl Waku {
    pub(super) fn agency_on_screen(&self) -> Option<&Agency> {
        let agencies = &self.control_ui.board.snapshot().agencies;
        self.control_ui
            .agency
            .shown
            .and_then(|id| agencies.iter().find(|agency| agency.project_id == id))
            .or_else(|| agencies.last())
    }
    /// Open the start form, with an idea when there is one.
    pub(in crate::app) fn propose_product(&mut self, idea: String, cx: &mut Context<Self>) {
        self.open_workspace_page(Page::Agency, cx);
        let ui = &mut self.control_ui.agency;
        ui.adding = true;
        if !idea.trim().is_empty() {
            ui.idea.update(cx, |input, cx| {
                input.set_content(idea.trim().to_owned(), cx)
            });
        }
        cx.notify();
    }
    /// How many decisions wait in all products, for the sidebar.
    pub(in crate::app) fn agency_asks(&self) -> usize {
        let board = self.control_ui.board.snapshot();
        board
            .agencies
            .iter()
            .map(|agency| asks(agency, &board.tasks).len())
            .sum()
    }

    /// Installed harnesses to work with, the one in use first.
    fn agency_harnesses(&self) -> Vec<AgencyHarness> {
        let first = self.default_harness();
        let mut kinds = vec![first];
        kinds.extend(
            [
                ProviderKind::Claude,
                ProviderKind::Codex,
                ProviderKind::OpenCode,
                ProviderKind::Grok,
                ProviderKind::Kimi,
            ]
            .into_iter()
            .filter(|kind| *kind != first),
        );
        kinds
            .into_iter()
            .filter(|kind| self.provider_enabled(*kind))
            .take(2)
            .map(|provider| AgencyHarness {
                provider,
                account_id: self.recent_account(provider),
                model: self
                    .provider_probe(provider)
                    .and_then(|probe| probe.preferred_model())
                    .map(|model| model.id.clone()),
            })
            .collect()
    }

    fn start_agency(&mut self, cx: &mut Context<Self>) {
        let ui = &mut self.control_ui.agency;
        if ui.starting {
            return;
        }
        let idea = ui.idea.read(cx).content().trim().to_owned();
        let name = ui.name.read(cx).content().trim().to_owned();
        ui.error = if idea.is_empty() {
            Some("Say in a sentence or two what it is and who it is for".into())
        } else if ui.project.is_none() && name.is_empty() {
            Some("Give it a working name. You can change it later".into())
        } else {
            None
        };
        if ui.error.is_some() {
            cx.notify();
            return;
        }
        let (project, from, autonomy) = (ui.project, STARTS[ui.from].0, ui.autonomy);
        let harnesses = self.agency_harnesses();
        if harnesses.is_empty() {
            self.control_ui.agency.error =
                Some("Install an agent first, such as Claude Code or Codex. See Harnesses".into());
            cx.notify();
            return;
        }
        self.control_ui.agency.starting = true;
        cx.notify();
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let project = match project {
                Some(id) => Ok(id),
                None => {
                    let made = {
                        let client = client.clone();
                        cx.background_executor()
                            .spawn(async move {
                                client.request(
                                    Uuid::nil(),
                                    Uuid::nil(),
                                    Rpc::CreateProject { name },
                                )
                            })
                            .await
                    };
                    match made {
                        Ok(ResponsePayload::ProjectFolder { path }) => this
                            .update(cx, |this, cx| {
                                this.open_project_folder(path, cx);
                                // The daemon has to know it before the crew does.
                                this.save();
                                this.open_workspace_page(Page::Agency, cx);
                                this.state.selected_project
                            })
                            .ok()
                            .flatten()
                            .ok_or_else(|| "The project could not be opened".to_owned()),
                        Ok(_) => Err("Unexpected response".into()),
                        Err(error) => Err(format!("{error:#}")),
                    }
                }
            };
            let result = match project {
                Ok(project_id) => {
                    let start = AgencyStart {
                        project_id,
                        idea,
                        from,
                        autonomy,
                        harnesses,
                    };
                    cx.background_executor()
                        .spawn(async move {
                            client.request(Uuid::nil(), Uuid::nil(), Rpc::StartAgency { start })
                        })
                        .await
                        .map(|response| (project_id, response))
                        .map_err(|error| format!("{error:#}"))
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.control_ui.agency.starting = false;
                match result {
                    Ok((project, ResponsePayload::Board { board })) => {
                        let ui = &mut this.control_ui.agency;
                        ui.adding = false;
                        ui.shown = Some(project);
                        ui.stage = None;
                        ui.idea.update(cx, |input, cx| input.clear(cx));
                        ui.name.update(cx, |input, cx| input.clear(cx));
                        this.install_board(board, cx);
                        this.refresh_workspace_control(cx);
                    }
                    Ok(_) => this.control_ui.agency.error = Some("Unexpected response".into()),
                    Err(error) => this.control_ui.agency.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_agency_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.agency;
        let agency = self.agency_on_screen().filter(|_| !ui.adding).cloned();
        let error = self
            .control_ui
            .board
            .error()
            .filter(|_| agency.is_some())
            .map(str::to_owned);
        let body = match &agency {
            Some(agency) => self.render_agency(agency, cx),
            None if self.control_ui.board.is_loaded() => self.render_agency_form(cx),
            None => div().into_any_element(),
        };
        div()
            .id("agency-page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(28.0))
            .pt(px(8.0))
            .pb(px(32.0))
            .child(
                div()
                    .w_full()
                    .max_w(px(PAGE_WIDTH))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap(px(22.0))
                    .children(error.map(|error| {
                        div()
                            .text_body()
                            .text_color(theme.danger)
                            .child(SharedString::from(error))
                    }))
                    .child(body),
            )
            .into_any_element()
    }

    fn render_agency_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let ui = &self.control_ui.agency;
        let label = |text: &'static str| {
            div()
                .text_body()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child(text)
        };
        let hint = |text: String| {
            div()
                .text_body()
                .line_height(sp(18.0))
                .text_color(theme.text_tertiary)
                .child(SharedString::from(text))
        };
        let field = |input: &Entity<TextInput>| {
            div()
                .w_full()
                .px(px(12.0))
                .py(px(9.0))
                .rounded(radius::MEDIUM)
                .border_1()
                .border_color(theme.border)
                .bg(theme.inset)
                .text_body()
                .text_color(theme.text)
                .child(input.clone())
        };
        let from = ui.from;
        let mut starts = segmented_track(&theme);
        for (index, (_, text)) in STARTS.iter().enumerate() {
            starts = starts.child(
                segment(("agency-from", index), *text, from == index, &theme).on_activation(
                    cx,
                    move |this, _, cx| {
                        this.control_ui.agency.from = index;
                        cx.notify();
                    },
                ),
            );
        }
        let autonomy = ui.autonomy;
        let mut asks = segmented_track(&theme);
        for (index, (choice, text, _)) in AUTONOMY.into_iter().enumerate() {
            asks =
                asks.child(
                    segment(("agency-asks", index), text, autonomy == choice, &theme)
                        .on_activation(cx, move |this, _, cx| {
                            this.control_ui.agency.autonomy = choice;
                            cx.notify();
                        }),
                );
        }
        let about = AUTONOMY
            .iter()
            .find(|(choice, ..)| *choice == autonomy)
            .map_or("", |(_, _, about)| about);
        let harnesses: Vec<_> = self
            .agency_harnesses()
            .iter()
            .map(|harness| harness.provider.display_name().to_string())
            .collect();
        let who = match harnesses.as_slice() {
            [] => "No agent is installed yet. Set one up under Harnesses.".to_owned(),
            [one] => format!(
                "{one} does the work with your own sign-in. Add a second agent under Harnesses and it checks the first one's work."
            ),
            [one, two, ..] => format!(
                "{one} does the work and {two} tests it, with your own sign-ins. Change any agent and its model later."
            ),
        };
        let family = self.state.characters.then(|| {
            div().flex().justify_center().gap(px(10.0)).children(
                Shape::ALL.into_iter().enumerate().map(|(index, shape)| {
                    let mood = [Mood::Resting, Mood::Working, Mood::Happy][index % 3];
                    Mascot::new(("agency-family", index), shape, mood, 44.0)
                }),
            )
        });
        let has_products = !self.control_ui.board.snapshot().agencies.is_empty();
        div()
            .w_full()
            .max_w(px(680.0))
            .mx_auto()
            .pt(px(24.0))
            .flex()
            .flex_col()
            .gap(px(22.0))
            .children(family)
            .child(
                div()
                    .text_center()
                    .font_family(crate::md::render::MONO_FAMILY)
                    .text_display()
                    .text_color(theme.text)
                    .child("What should your agency make?"),
            )
            .child(hint("Tell it the idea. It finds out who needs it, designs, builds, tests, launches, brings people to it and looks after it. You decide what matters.".into()).text_center())
            .child(field(&ui.idea))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(label("Where is it now?"))
                    .child(div().flex().child(starts)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(label("Project"))
                    .child(self.render_agency_project(cx))
                    .when(ui.project.is_none(), |group| {
                        group.child(field(&ui.name))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(label("When should it ask you?"))
                    .child(div().flex().child(asks))
                    .child(hint(about.to_owned())),
            )
            .child(hint(who))
            .children(ui.error.clone().map(|error| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .text_body()
                    .text_color(theme.danger)
                    .child(icon("icons/alert.svg", 13.0, theme.danger))
                    .child(SharedString::from(error))
            }))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .gap(px(8.0))
                    .when(has_products, |row| {
                        row.child(
                            button("agency-cancel", "Cancel", Tone::Ghost, &theme).on_activation(
                                cx,
                                |this, _, cx| {
                                    this.control_ui.agency.adding = false;
                                    cx.notify();
                                },
                            ),
                        )
                    })
                    .child(
                        button(
                            "agency-start",
                            if ui.starting {
                                "Getting everyone ready…"
                            } else {
                                "Start"
                            },
                            Tone::Primary,
                            &theme,
                        )
                        .when(!ui.starting, |button| {
                            button.on_activation(cx, |this, _, cx| this.start_agency(cx))
                        }),
                    ),
            )
            .into_any_element()
    }

    fn render_agency_project(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let taken: HashSet<Uuid> = self
            .control_ui
            .board
            .snapshot()
            .agencies
            .iter()
            .map(|agency| agency.project_id)
            .collect();
        let projects: Vec<_> = self
            .state
            .projects
            .iter()
            .filter(|project| !project.is_projectless() && !taken.contains(&project.id))
            .map(|project| (project.id, project.display_name()))
            .collect();
        let selected = self.control_ui.agency.project;
        let value = selected
            .and_then(|id| projects.iter().find(|(project, _)| *project == id))
            .map_or_else(|| "A new project".to_owned(), |(_, name)| name.clone());
        let handle = self.menu_handle("agency-project", cx);
        let weak = cx.entity().downgrade();
        dropdown_menu(
            form_select("agency-project", value, &theme),
            "agency-project-menu",
            &handle,
            MenuAlign::BelowLeft,
            move |_| {
                std::iter::once((None, "A new project".to_owned()))
                    .chain(projects.iter().map(|(id, name)| (Some(*id), name.clone())))
                    .map(|(id, name)| {
                        let weak = weak.clone();
                        MenuItem::new(name, move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.control_ui.agency.project = id;
                                cx.notify();
                            });
                        })
                        .selected(selected == id)
                    })
                    .collect()
            },
        )
        .into_any_element()
    }

    fn render_agency(&self, agency: &Agency, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(24.0))
            .child(self.render_agency_header(agency, cx))
            .child(self.render_agency_stages(agency, &theme, cx))
            .children(self.render_agency_asks(agency, &theme, cx))
            .when(
                agency.stage >= Stage::Launch || self.has_posts(agency.project_id),
                |page| page.child(self.render_product(agency.project_id, &theme, cx)),
            )
            .child(self.render_agency_crew(agency, &theme, cx))
            .child(self.render_agency_tasks(agency, &theme, cx))
            .into_any_element()
    }

    fn render_agency_header(&self, agency: &Agency, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::workspace(cx);
        let project = agency.project_id;
        let products: Vec<_> = self
            .control_ui
            .board
            .snapshot()
            .agencies
            .iter()
            .map(|other| (other.project_id, self.board_project(other.project_id)))
            .collect();
        let handle = self.menu_handle("agency-product", cx);
        let weak = cx.entity().downgrade();
        let title = dropdown_menu(
            div()
                .id("agency-product")
                .tab_index(0)
                .flex()
                .items_center()
                .gap(px(6.0))
                .rounded(radius::SMALL)
                .cursor_default()
                .hover(|style| style.bg(theme.overlay))
                .focus_visible(|style| style.border_1().border_color(theme.accent))
                .text_page()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text)
                .child(SharedString::from(self.board_project(project)))
                .child(icon("icons/chevron-down.svg", 13.0, theme.text_tertiary)),
            "agency-product-menu",
            &handle,
            MenuAlign::BelowLeft,
            move |_| {
                let mut items: Vec<_> = products
                    .iter()
                    .map(|(id, name)| {
                        let (weak, id) = (weak.clone(), *id);
                        MenuItem::new(name.clone(), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.control_ui.agency.shown = Some(id);
                                this.control_ui.agency.stage = None;
                                this.refresh_product(cx);
                                cx.notify();
                            });
                        })
                        .selected(id == project)
                    })
                    .collect();
                items.push(MenuItem::Separator);
                let weak = weak.clone();
                items.push(
                    MenuItem::new("New product", move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.control_ui.agency.adding = true;
                            this.control_ui.agency.project = None;
                            cx.notify();
                        });
                    })
                    .icon("icons/plus.svg"),
                );
                items
            },
        );
        let autonomy = agency.autonomy;
        let ask_handle = self.menu_handle("agency-autonomy", cx);
        let weak = cx.entity().downgrade();
        let asks_when = AUTONOMY
            .iter()
            .find(|(choice, ..)| *choice == autonomy)
            .map_or("", |(_, label, _)| label);
        let asking = dropdown_menu(
            button(
                "agency-autonomy",
                format!("Asks you: {}", asks_when.to_lowercase()),
                Tone::Ghost,
                &theme,
            ),
            "agency-autonomy-menu",
            &ask_handle,
            MenuAlign::BelowRight,
            move |_| {
                let mut items: Vec<_> = AUTONOMY
                    .into_iter()
                    .map(|(choice, label, _)| {
                        let weak = weak.clone();
                        MenuItem::new(label, move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.board_request(
                                    Rpc::SetAgencyAutonomy {
                                        project_id: project,
                                        autonomy: choice,
                                    },
                                    false,
                                    cx,
                                )
                            });
                        })
                        .selected(choice == autonomy)
                    })
                    .collect();
                items.push(MenuItem::Separator);
                let weak = weak.clone();
                items.push(MenuItem::new(
                    "End the agency, keep its work",
                    move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.board_request(
                                Rpc::EndAgency {
                                    project_id: project,
                                },
                                false,
                                cx,
                            )
                        });
                    },
                ));
                items
            },
        );
        let paused = agency.paused;
        div()
            .flex()
            .items_start()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(div().flex().child(title))
                    .child(
                        div()
                            .max_w(px(640.0))
                            .text_body()
                            .line_height(sp(18.0))
                            .line_clamp(2)
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(agency.idea.clone())),
                    ),
            )
            .child(asking)
            .child(
                icon_label_button(
                    "agency-pause",
                    if paused {
                        "icons/play.svg"
                    } else {
                        "icons/hourglass.svg"
                    },
                    if paused { "Go on" } else { "Pause" },
                    Tone::Secondary,
                    &theme,
                )
                .on_activation(cx, move |this, _, cx| {
                    this.board_request(
                        Rpc::PauseAgency {
                            project_id: project,
                            paused: !paused,
                        },
                        false,
                        cx,
                    )
                }),
            )
            .into_any_element()
    }

    /// The way from idea to upkeep, and how far this product is.
    fn render_agency_stages(
        &self,
        agency: &Agency,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let board = &self.control_ui.board.snapshot().tasks;
        let shown = self.control_ui.agency.stage.unwrap_or(agency.stage);
        let mut row = div().w_full().flex().gap(px(8.0));
        for stage in Stage::ALL {
            let (done, all) = agency.progress(stage, board);
            let past = stage < agency.stage || (stage == agency.stage && agency.waiting);
            let now = stage == agency.stage && !agency.waiting;
            let share = if past {
                1.0
            } else if all == 0 {
                0.0
            } else {
                done as f32 / all as f32
            };
            let state = if past {
                "Done".to_owned()
            } else if stage == Stage::Care && now {
                "Every week".into()
            } else if now {
                format!("{done} of {all}")
            } else {
                "Later".into()
            };
            let theme = *theme;
            row = row.child(
                div()
                    .id(("agency-stage", stage as usize))
                    .tab_index(0)
                    .flex_1()
                    .min_w_0()
                    .px(px(10.0))
                    .py(px(9.0))
                    .rounded(radius::MEDIUM)
                    .border_1()
                    .border_color(if shown == stage {
                        theme.border_strong
                    } else {
                        gpui::transparent_black()
                    })
                    .when(shown == stage, |cell| cell.bg(theme.raised))
                    .hover(|style| style.bg(theme.overlay))
                    .focus_visible(|style| style.border_color(theme.accent))
                    .cursor_default()
                    .flex()
                    .flex_col()
                    .gap(px(7.0))
                    .tooltip(Tooltip::text(stage.outcome()))
                    .on_activation(cx, move |this, _, cx| {
                        this.control_ui.agency.stage = Some(stage);
                        cx.notify();
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_body()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if past || now {
                                theme.text
                            } else {
                                theme.text_tertiary
                            })
                            .child(div().min_w_0().truncate().child(stage.label()))
                            .when(past, |line| {
                                line.child(icon("icons/check.svg", 11.0, theme.success))
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(3.0))
                            .rounded_full()
                            .bg(theme.overlay_strong)
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .w(gpui::relative(share))
                                    .bg(if past { theme.success } else { theme.accent }),
                            ),
                    )
                    .child(
                        div()
                            .text_meta()
                            .text_color(theme.text_tertiary)
                            .child(state),
                    ),
            );
        }
        row.into_any_element()
    }

    fn render_agency_asks(
        &self,
        agency: &Agency,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let board = &self.control_ui.board.snapshot().tasks;
        let asks = asks(agency, board);
        if asks.is_empty() {
            return None;
        }
        let project = agency.project_id;
        let rows = asks.into_iter().enumerate().filter_map(|(index, ask)| {
            let task = |id: Uuid| board.iter().find(|task| task.id == id);
            let answer = match &ask {
                Ask::Accept(id) | Ask::Unblock(id)
                    if self.control_ui.agency.answering == Some(*id) =>
                {
                    Some(self.render_agency_answer(*id, theme, cx))
                }
                _ => None,
            };
            let (path, color, title, text, actions): (_, _, String, String, Vec<AnyElement>) =
                match ask {
                    Ask::OpenStage(next) => (
                        "icons/check.svg",
                        theme.success,
                        format!("{} is done", agency.stage.label()),
                        format!("Next: {}. {}.", next.label(), next.outcome()),
                        vec![
                            button(
                                ("agency-open-stage", index),
                                format!("Go on to {}", next.label()),
                                Tone::Primary,
                                theme,
                            )
                            .on_activation(cx, move |this, _, cx| {
                                this.control_ui.agency.stage = None;
                                this.board_request(
                                    Rpc::OpenNextStage {
                                        project_id: project,
                                    },
                                    false,
                                    cx,
                                )
                            })
                            .into_any_element(),
                        ],
                    ),
                    Ask::Allow(id) => (
                        "icons/shield-check.svg",
                        theme.warning,
                        format!("May they {}?", lower_first(&task(id)?.title)),
                        "This becomes public or costs money, so it starts only with your yes."
                            .into(),
                        vec![
                            self.agency_task_button(
                                ("agency-look", index),
                                "Look first",
                                id,
                                theme,
                                cx,
                            ),
                            button(
                                ("agency-allow", index),
                                "Yes, go ahead",
                                Tone::Primary,
                                theme,
                            )
                            .on_activation(cx, move |this, _, cx| {
                                this.move_board_card(id, BoardState::Ready, None, cx)
                            })
                            .into_any_element(),
                        ],
                    ),
                    Ask::Accept(id) => (
                        "icons/check.svg",
                        theme.success,
                        format!("Finished: {}", task(id)?.title),
                        excerpt(task(id)?.note.as_deref().unwrap_or("Look at the result.")),
                        vec![
                            self.agency_task_button(("agency-look", index), "Look", id, theme, cx),
                            self.agency_answer_button(index, "Send back", id, theme, cx),
                            button(("agency-accept", index), "Accept", Tone::Primary, theme)
                                .on_activation(cx, move |this, _, cx| {
                                    this.move_board_card(id, BoardState::Done, None, cx)
                                })
                                .into_any_element(),
                        ],
                    ),
                    Ask::Unblock(id) => (
                        "icons/alert.svg",
                        theme.warning,
                        format!("Stuck: {}", task(id)?.title),
                        excerpt(task(id)?.note.as_deref().unwrap_or("It needs your help.")),
                        vec![
                            self.agency_task_button(("agency-look", index), "Look", id, theme, cx),
                            self.agency_answer_button(index, "Answer", id, theme, cx),
                        ],
                    ),
                };
            Some(
                div()
                    .w_full()
                    .px(px(14.0))
                    .py(px(11.0))
                    .when(index > 0, |row| row.border_t_1().border_color(theme.border))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .child(icon(path, 14.0, color))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_body()
                                    .line_height(sp(18.0))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text)
                                            .child(SharedString::from(title)),
                                    )
                                    .child(
                                        div()
                                            .line_clamp(5)
                                            .text_color(theme.text_secondary)
                                            .child(SharedString::from(text)),
                                    ),
                            )
                            .child(div().flex_none().flex().gap(px(8.0)).children(actions)),
                    )
                    .children(answer),
            )
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(agency_heading("For you", theme))
                .child(card(theme).children(rows.collect::<Vec<_>>()))
                .into_any_element(),
        )
    }

    fn agency_answer_button(
        &self,
        index: usize,
        label: &'static str,
        task: Uuid,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        button(("agency-answer", index), label, Tone::Secondary, theme)
            .on_activation(cx, move |this, window, cx| {
                let ui = &mut this.control_ui.agency;
                ui.answering = (ui.answering != Some(task)).then_some(task);
                ui.answer.update(cx, |input, cx| input.clear(cx));
                let focus = ui.answer.read(cx).focus();
                window.focus(&focus, cx);
                cx.notify();
            })
            .into_any_element()
    }
    fn render_agency_answer(
        &self,
        task: Uuid,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .w_full()
            .pl(px(26.0))
            .flex()
            .items_end()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(8.0))
                    .rounded(radius::MEDIUM)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.inset)
                    .text_body()
                    .text_color(theme.text)
                    .child(self.control_ui.agency.answer.clone()),
            )
            .child(
                button("agency-send", "Send", Tone::Primary, theme).on_activation(
                    cx,
                    move |this, _, cx| {
                        let ui = &mut this.control_ui.agency;
                        let text = ui.answer.read(cx).content().trim().to_owned();
                        ui.answering = None;
                        this.move_board_card(task, BoardState::Ready, Some(text), cx);
                    },
                ),
            )
            .into_any_element()
    }

    /// Opens the conversation about a task, or the task when nobody began.
    fn agency_task_button(
        &self,
        id: impl Into<gpui::ElementId>,
        label: &'static str,
        task: Uuid,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        button(id, label, Tone::Ghost, theme)
            .on_activation(cx, move |this, _, cx| this.open_agency_task(task, cx))
            .into_any_element()
    }
    fn open_agency_task(&mut self, task: Uuid, cx: &mut Context<Self>) {
        let thread = self
            .control_ui
            .board
            .snapshot()
            .tasks
            .iter()
            .find(|other| other.id == task)
            .and_then(|task| task.thread)
            .filter(|thread| self.state.sessions.iter().any(|s| s.id == *thread));
        match thread {
            Some(thread) => self.select_session(thread, cx),
            None => self.open_board_task(task, cx),
        }
    }

    /// The hierarchy: you, the head, their leads, and the people of each lead.
    fn render_agency_crew(
        &self,
        agency: &Agency,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let head = agency
            .crew
            .iter()
            .find(|member| member.reports_to.is_none());
        let leads: Vec<_> = agency
            .crew
            .iter()
            .filter(|member| head.is_some_and(|head| member.reports_to == Some(head.agent_id)))
            .collect();
        let mut columns = Vec::new();
        for lead in leads {
            let mut column = div()
                .flex_1()
                .min_w(px(176.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(self.render_crew_member(agency, lead, true, theme, cx));
            for member in agency
                .crew
                .iter()
                .filter(|member| member.reports_to == Some(lead.agent_id))
            {
                column = column.child(
                    div()
                        .ml(px(14.0))
                        .border_l_1()
                        .border_color(theme.border)
                        .child(self.render_crew_member(agency, member, false, theme, cx)),
                );
            }
            columns.push(column);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(agency_heading("Who is on it", theme).flex_1())
                    .children(self.render_crew_workplace(agency, theme, cx)),
            )
            .child(
                card(theme)
                    .p(px(12.0))
                    .gap(px(10.0))
                    .children(head.map(|head| {
                        div()
                            .flex()
                            .justify_center()
                            .child(self.render_crew_member(agency, head, true, theme, cx))
                    }))
                    .child(div().h(px(1.0)).w_full().bg(theme.border))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_start()
                            .gap(px(10.0))
                            .children(columns),
                    ),
            )
            .into_any_element()
    }

    /// One choice for everyone; each person's own form can differ from it.
    fn render_crew_workplace(
        &self,
        agency: &Agency,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let helpers = self.helping_computers();
        if helpers.is_empty() {
            return None;
        }
        let places: HashSet<Option<Uuid>> = self
            .crew_agents(agency)
            .map(|agent| agent.execution.computer)
            .collect();
        let label = match places.iter().next() {
            Some(place) if places.len() == 1 => format!("Works on: {}", self.workplace(*place)),
            _ => "Works on several computers".into(),
        };
        let menu = self.menu_handle("crew-workplace-menu", cx);
        let weak = cx.entity().downgrade();
        let project = agency.project_id;
        Some(
            dropdown_menu(
                button("crew-workplace", label, Tone::Ghost, theme).tooltip(Tooltip::text(
                    "Where the crew's agents run, for all your products",
                )),
                "crew-workplace-menu",
                &menu,
                MenuAlign::BelowRight,
                move |_| {
                    std::iter::once((None, "This computer".to_owned()))
                        .chain(
                            helpers
                                .iter()
                                .map(|(id, name, _)| (Some(*id), name.clone())),
                        )
                        .map(|(computer, name)| {
                            let weak = weak.clone();
                            MenuItem::new(name, move |_, cx| {
                                let _ = weak
                                    .update(cx, |this, cx| this.move_crew(project, computer, cx));
                            })
                            .selected(places.len() == 1 && places.contains(&computer))
                        })
                        .collect()
                },
            )
            .into_any_element(),
        )
    }
    fn crew_agents<'a>(&'a self, agency: &'a Agency) -> impl Iterator<Item = &'a AgentProfile> {
        self.control_ui
            .snapshot
            .records
            .iter()
            .filter_map(|record| match record {
                ControlRecord::Agent(agent)
                    if agency.crew.iter().any(|member| member.agent_id == agent.id) =>
                {
                    Some(agent)
                }
                _ => None,
            })
    }
    /// Whoever is working finishes where they are; the next task starts there.
    fn move_crew(&mut self, project: Uuid, computer: Option<Uuid>, cx: &mut Context<Self>) {
        let Some(agency) = self
            .agency_on_screen()
            .filter(|agency| agency.project_id == project)
        else {
            return;
        };
        let agents: Vec<_> = self
            .crew_agents(agency)
            .filter(|agent| agent.execution.computer != computer)
            .cloned()
            .collect();
        let mut revision = self.control_ui.snapshot.revision;
        let client = self.daemon.client();
        self.check_workplace(computer);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(smol::unblock(move || -> anyhow::Result<()> {
                    for mut agent in agents {
                        agent.execution.computer = computer;
                        let saved = client.request(
                            Uuid::nil(),
                            Uuid::nil(),
                            Rpc::SaveWorkspaceRecord {
                                expected_revision: revision,
                                record: ControlRecord::Agent(agent),
                            },
                        )?;
                        if let ResponsePayload::WorkspaceControl { snapshot } = saved {
                            revision = snapshot.revision;
                        }
                    }
                    Ok(())
                }))
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.control_ui.agency.error = Some(format!("{error:#}"));
                }
                this.control_request(Rpc::LoadWorkspaceControl, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn render_crew_member(
        &self,
        agency: &Agency,
        member: &CrewMember,
        lead: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = member.agent_id;
        let agent = self
            .control_ui
            .snapshot
            .records
            .iter()
            .find_map(|record| match record {
                ControlRecord::Agent(agent) if agent.id == id => Some(agent),
                _ => None,
            });
        let doing = doing(agency, self.control_ui.board.snapshot(), id, |thread| {
            self.state
                .sessions
                .iter()
                .any(|s| s.id == thread && s.status == SessionStatus::Waiting)
        });
        let name = agent.map_or_else(|| "Removed".to_owned(), |agent| agent.name.clone());
        let (thread, busy) = (doing.thread, doing.thread.is_some());
        let theme = *theme;
        // Everyone is someone: the same person always looks the same, and
        // those next to each other never do.
        let place = agency.crew.iter().position(|other| other == member);
        let shape = Shape::ALL[place.unwrap_or_default() % Shape::ALL.len()];
        div()
            .id(SharedString::from(format!("crew-{}-{id}", member.role)))
            .tab_index(0)
            .min_w_0()
            .px(px(8.0))
            .py(px(6.0))
            .rounded(radius::MEDIUM)
            .border_1()
            .border_color(gpui::transparent_black())
            .flex()
            .items_center()
            .gap(px(9.0))
            .cursor_default()
            .hover(|style| style.bg(theme.overlay))
            .focus_visible(|style| style.border_color(theme.accent))
            .tooltip(Tooltip::text(match (busy, agent) {
                (true, _) => "Watch or talk to them".to_owned(),
                (false, Some(agent)) => {
                    let place = match agent.execution.computer {
                        Some(_) => format!(" on {}", self.workplace(agent.execution.computer)),
                        None => String::new(),
                    };
                    format!("{}{place}. Change their instructions or model", uses(agent))
                }
                (false, None) => "This agent was removed".into(),
            }))
            .on_activation(cx, move |this, _, cx| match thread {
                Some(thread) if this.state.sessions.iter().any(|s| s.id == thread) => {
                    this.select_session(thread, cx)
                }
                _ => this.edit_agency_agent(id, cx),
            })
            .when(self.state.characters, |row| {
                row.child(Mascot::new(
                    SharedString::from(format!("crew-mascot-{}", member.role)),
                    shape,
                    doing.mood,
                    if lead { 34.0 } else { 26.0 },
                ))
            })
            .child(
                div()
                    .min_w_0()
                    .text_body()
                    .line_height(sp(17.0))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text)
                            .child(SharedString::from(name)),
                    )
                    .child(
                        div()
                            .line_clamp(2)
                            .text_meta()
                            .text_color(match doing.mood {
                                Mood::Working => theme.accent,
                                Mood::Waiting | Mood::Stuck => theme.warning,
                                _ => theme.text_tertiary,
                            })
                            .child(SharedString::from(doing.line)),
                    ),
            )
            .into_any_element()
    }
    fn edit_agency_agent(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let record = self
            .control_ui
            .snapshot
            .records
            .iter()
            .find(|record| record.id() == id)
            .cloned();
        if let Some(record) = record {
            self.open_workspace_page(Page::Teams, cx);
            self.edit_control_record(record, cx);
        }
    }

    fn render_agency_tasks(
        &self,
        agency: &Agency,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let stage = self.control_ui.agency.stage.unwrap_or(agency.stage);
        let board = self.control_ui.board.snapshot();
        let rows = agency
            .tasks
            .iter()
            .filter(|entry| entry.stage == stage)
            .filter_map(|entry| Some((entry, board.tasks.iter().find(|t| t.id == entry.task_id)?)))
            .take(TASKS_SHOWN)
            .map(|(entry, task)| {
                let (path, color, state) = match task.state {
                    BoardState::Backlog if entry.careful => (
                        "icons/shield-check.svg",
                        theme.text_tertiary,
                        "Asks you first",
                    ),
                    BoardState::Backlog => ("icons/minus.svg", theme.text_ghost, "Later"),
                    BoardState::Ready => ("icons/hourglass.svg", theme.text_secondary, "Next"),
                    BoardState::Working => ("icons/loader-circle.svg", theme.accent, "Working"),
                    BoardState::Review if entry.review.is_some() => {
                        ("icons/eye.svg", theme.accent, "Being checked")
                    }
                    BoardState::Review => ("icons/eye.svg", theme.text_secondary, "To check"),
                    BoardState::Blocked => ("icons/alert.svg", theme.warning, "Stuck"),
                    BoardState::Done => ("icons/check.svg", theme.success, "Done"),
                    BoardState::Canceled => ("icons/x.svg", theme.text_ghost, "Dropped"),
                };
                let id = task.id;
                let theme = *theme;
                let mark = icon(path, 13.0, color);
                div()
                    .id(SharedString::from(format!("agency-task-{id}")))
                    .tab_index(0)
                    .w_full()
                    .px(px(10.0))
                    .h(px(36.0))
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_color(gpui::transparent_black())
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .cursor_default()
                    .text_body()
                    .hover(|style| style.bg(theme.overlay))
                    .focus_visible(|style| style.border_color(theme.accent))
                    .on_activation(cx, move |this, _, cx| this.open_agency_task(id, cx))
                    .child(if task.state == BoardState::Working {
                        motion::spin_slow(mark).into_any_element()
                    } else {
                        mark.into_any_element()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if task.state.closed() {
                                theme.text_secondary
                            } else {
                                theme.text
                            })
                            .child(SharedString::from(task.title.clone())),
                    )
                    .children(entry.every_days.map(|days| {
                        div()
                            .flex_none()
                            .text_meta()
                            .text_color(theme.text_tertiary)
                            .child(if days == 7 {
                                "Weekly".to_owned()
                            } else {
                                format!("Every {days} days")
                            })
                    }))
                    .child(
                        div()
                            .w(px(130.0))
                            .flex_none()
                            .truncate()
                            .text_color(theme.text_tertiary)
                            .child(SharedString::from(self.board_owner(task.owner))),
                    )
                    .child(
                        div()
                            .w(px(100.0))
                            .flex_none()
                            .text_color(color)
                            .child(state),
                    )
            })
            .collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(agency_heading(stage.label(), theme).flex_1())
                    .child(
                        button("agency-board", "Open the board", Tone::Ghost, theme)
                            .on_activation(cx, |this, _, cx| {
                                this.open_workspace_page(Page::Board, cx)
                            }),
                    )
                    .child(
                        button("agency-files", "See what they made", Tone::Ghost, theme)
                            .on_activation(cx, |this, _, cx| {
                                this.open_workspace_page(Page::Artifacts, cx)
                            }),
                    ),
            )
            .child(card(theme).p(px(4.0)).children(rows))
            .into_any_element()
    }
}

fn agency_heading(text: &'static str, theme: &Theme) -> Div {
    div()
        .text_body()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text)
        .child(text)
}
/// Enough of a note to decide on; the rest is in the conversation.
fn excerpt(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(600)
        .collect()
}
fn lower_first(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One lead, one worker and one task, as the page sees them.
    fn product(state: BoardState) -> (Agency, Board, Uuid, Uuid) {
        let (lead, worker) = (Uuid::new_v4(), Uuid::new_v4());
        let (project, task) = (Uuid::new_v4(), Uuid::new_v4());
        let agency = Agency {
            project_id: project,
            idea: "Maps".into(),
            autonomy: Autonomy::EveryStage,
            stage: Stage::Build,
            waiting: false,
            paused: false,
            team_id: Uuid::new_v4(),
            crew: vec![
                CrewMember {
                    role: "director".into(),
                    agent_id: lead,
                    reports_to: None,
                },
                CrewMember {
                    role: "engineer".into(),
                    agent_id: worker,
                    reports_to: Some(lead),
                },
            ],
            tasks: vec![AgencyTask {
                task_id: task,
                stage: Stage::Build,
                after: vec![],
                careful: false,
                plans: None,
                every_days: None,
                rounds: 0,
                review: None,
                done_at: None,
            }],
            started_at: 0,
        };
        let board = Board {
            tasks: vec![BoardTask {
                id: task,
                number: 4,
                project_id: project,
                goal_id: None,
                parent_id: None,
                title: "Save maps".into(),
                detail: String::new(),
                state,
                owner: Some(worker),
                thread: Some(Uuid::new_v4()),
                note: None,
                revision: 1,
                created_at: 0,
                updated_at: 0,
            }],
            ..Default::default()
        };
        (agency, board, lead, worker)
    }

    #[test]
    fn everyone_shows_what_they_are_doing_now() {
        let (mut agency, mut board, lead, worker) = product(BoardState::Working);
        let line = |agency: &Agency, board: &Board, who, asks| doing(agency, board, who, |_| asks);
        assert_eq!(line(&agency, &board, worker, false).line, "#4 Save maps");
        assert_eq!(line(&agency, &board, worker, true).mood, Mood::Waiting);
        assert_eq!(line(&agency, &board, lead, false).line, "Free");
        board.tasks[0].state = BoardState::Review;
        let review = Uuid::new_v4();
        agency.tasks[0].review = Some(review);
        let reviewing = line(&agency, &board, lead, false);
        assert_eq!(reviewing.line, "Reviewing #4 Save maps");
        assert_eq!(reviewing.thread, Some(review));
        board.tasks[0].state = BoardState::Ready;
        agency.tasks[0].review = None;
        assert_eq!(line(&agency, &board, worker, false).line, "1 task waiting");
        agency.paused = true;
        assert_eq!(line(&agency, &board, worker, false).mood, Mood::Asleep);
    }

    #[test]
    fn only_what_a_person_must_decide_is_asked() {
        let (mut agency, mut board, ..) = product(BoardState::Review);
        let id = agency.tasks[0].task_id;
        assert!(
            asks(&agency, &board.tasks).is_empty(),
            "the lead checks this"
        );
        agency.autonomy = Autonomy::EveryTask;
        assert_eq!(asks(&agency, &board.tasks), [Ask::Accept(id)]);
        agency.tasks[0].careful = true;
        board.tasks[0].state = BoardState::Backlog;
        assert_eq!(asks(&agency, &board.tasks), [Ask::Allow(id)]);
        board.tasks[0].state = BoardState::Blocked;
        agency.waiting = true;
        assert_eq!(
            asks(&agency, &board.tasks),
            [Ask::Unblock(id), Ask::OpenStage(Stage::Check)]
        );
        assert_eq!(lower_first("Put it online"), "put it online");
    }
}
