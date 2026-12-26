//! "Continue with…": carry a task on with another harness or account. The
//! user picks where to go and sends the first message; Ion never switches on
//! its own, even when a plan limit is reached.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Destination {
    provider: ProviderKind,
    account: Option<Uuid>,
    label: String,
}

/// A fresh task in the same folder that knows where it came from.
fn continuation(
    mut next: AgentSession,
    source: &AgentSession,
    destination: &Destination,
) -> AgentSession {
    next.account_id = destination.account;
    next.workspace = source.workspace.clone();
    next.runtime_mode = source.runtime_mode;
    next.auto_title = Some(source.display_title().to_owned());
    next.continued_from = Some(source.id);
    // An empty chat with the same harness is the same work, so it keeps its model.
    if next.provider == source.provider {
        next.model.clone_from(&source.model);
        next.reasoning_effort.clone_from(&source.reasoning_effort);
        next.service_tier.clone_from(&source.service_tier);
        next.context_window.clone_from(&source.context_window);
    }
    next
}

impl Waku {
    fn destinations(&self, source: &AgentSession) -> Vec<Destination> {
        let mut found = Vec::new();
        for provider in ProviderKind::ALL {
            if !self.provider_enabled(provider) {
                continue;
            }
            let accounts = self.accounts_for(provider);
            if accounts.len() < 2 {
                found.push(Destination {
                    provider,
                    account: None,
                    label: provider.display_name().to_owned(),
                });
                continue;
            }
            found.extend(accounts.iter().filter(|a| a.signed_in).map(|account| {
                let name = super::accounts::account_choice(account);
                Destination {
                    provider,
                    account: account.id,
                    label: format!("{} · {name}", provider.display_name()),
                }
            }));
        }
        found.retain(|to| (to.provider, to.account) != (source.provider, source.account_id));
        found
    }

    fn can_continue_elsewhere(session: &AgentSession) -> bool {
        !session.messages.is_empty() && !session.is_busy() && session.team_assignment.is_none()
    }

    fn continue_with(&mut self, source: Uuid, to: Destination, cx: &mut Context<Self>) {
        // The menu may have stayed open while the task changed.
        let Some(source) = self
            .state
            .sessions
            .iter()
            .find(|session| session.id == source)
            .filter(|session| session.detail_loaded && Self::can_continue_elsewhere(session))
        else {
            return;
        };
        let note = waku_client::handoff::handoff_note(source);
        let fresh = self.state.new_session(source.project_id, to.provider);
        let next = continuation(fresh, source, &to);
        let id = next.id;
        self.composer_drafts.set(
            crate::persistence::ComposerDraftKey::for_session(&next),
            crate::persistence::ComposerDraft {
                text: note,
                attachments: Vec::new(),
            },
        );
        self.state.push_session(next);
        self.select_session(id, cx);
        self.save();
        self.schedule_composer_draft_save(cx);
        cx.notify();
    }

    /// Carry on in an empty chat with the same harness and account, taking
    /// along what the work is about.
    pub(super) fn continue_fresh(&mut self, source: Uuid, cx: &mut Context<Self>) {
        let same = self
            .state
            .sessions
            .iter()
            .find(|session| session.id == source)
            .map(|session| Destination {
                provider: session.provider,
                account: session.account_id,
                label: String::new(),
            });
        if let Some(same) = same {
            self.continue_with(source, same, cx);
        }
    }

    pub(super) fn continue_menu(
        &self,
        id: &'static str,
        label: String,
        session: &AgentSession,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !Self::can_continue_elsewhere(session) {
            return None;
        }
        let destinations = self.destinations(session);
        if destinations.is_empty() {
            return None;
        }
        let source = session.id;
        let weak = cx.entity().downgrade();
        let handle = self.menu_handle(id, cx);
        Some(dropdown_menu(
            MenuChip::new(id)
                .label(label)
                .filled()
                .selected(handle.is_open()),
            id,
            &handle,
            MenuAlign::AboveLeft,
            move |_| {
                destinations
                    .iter()
                    .map(|to| {
                        let weak = weak.clone();
                        let to = to.clone();
                        MenuItem::new(to.label.clone(), move |_, cx| {
                            let _ = weak
                                .update(cx, |this, cx| this.continue_with(source, to.clone(), cx));
                        })
                    })
                    .collect()
            },
        ))
    }

    /// The everyday route, beside the model and account of a started task.
    pub(super) fn render_continue_control(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.selected_session()?;
        // The notice above the composer offers the same choice.
        if matches!(
            self.plan_warning(session),
            Some(
                super::limits::Warning::LimitReached { .. }
                    | super::limits::Warning::LimitClose { .. }
            )
        ) {
            return None;
        }
        self.continue_menu(
            "composer-continue",
            tr!("handoff.continue_with"),
            session,
            cx,
        )
    }

    /// The header's way back to the task this one continues.
    pub(super) fn render_continued_from(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let source = self.selected_session()?.continued_from?;
        let source = self
            .state
            .sessions
            .iter()
            .find(|session| session.id == source)?;
        let (id, provider) = (source.id, source.provider);
        Some(
            self.control_button(
                "header-continued-from",
                tr!("handoff.continued_from", provider = provider.short_name()),
                cx,
                move |this, _, cx| this.select_session(id, cx),
            )
            .flex_none()
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_continued_task_keeps_the_folder_but_none_of_the_conversation() {
        let project = Uuid::new_v4();
        let mut source = AgentSession::new(project, ProviderKind::Claude);
        source.set_title("Fix login");
        source.workspace = SessionWorkspace::Worktree {
            path: "/work/login".into(),
            branch: "fix-login".into(),
        };
        source.runtime_mode = RuntimeMode::FullAccess;
        source.push_message(crate::model::MessageRole::User, "Fix it");
        let account = Uuid::new_v4();
        let next = continuation(
            AgentSession::new(project, ProviderKind::Codex),
            &source,
            &Destination {
                provider: ProviderKind::Codex,
                account: Some(account),
                label: String::new(),
            },
        );
        assert_eq!(next.provider, ProviderKind::Codex);
        assert_eq!(next.account_id, Some(account));
        assert_eq!(next.workspace, source.workspace);
        assert_eq!(next.runtime_mode, RuntimeMode::FullAccess);
        assert_eq!(next.display_title(), "Fix login");
        assert_eq!(next.continued_from, Some(source.id));
        assert!(next.messages.is_empty() && next.provider_cursor.is_none());
        // It has its own draft and place in the list before the first message.
        assert!(next.has_started());
        // Another harness has other models; the same one keeps what was chosen.
        source.model = Some("chosen".into());
        assert_eq!(next.model, None);
        let same = continuation(
            AgentSession::new(project, ProviderKind::Claude),
            &source,
            &Destination {
                provider: ProviderKind::Claude,
                account: None,
                label: String::new(),
            },
        );
        assert_eq!(same.model.as_deref(), Some("chosen"));
    }
}
