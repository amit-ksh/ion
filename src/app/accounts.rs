//! Several sign-ins for one harness: the Settings list, the choice a new task
//! makes, and the requests behind them. The daemon owns the accounts; frames
//! read only the snapshot kept here.
use waku_client::Command as Rpc;
use waku_client::accounts::{ACCOUNT_PROVIDERS, HarnessAccountStatus, HarnessAccounts};

use super::*;

const SIGN_IN_POLL: Duration = Duration::from_secs(2);

pub(super) struct AccountsUi {
    list: HarnessAccounts,
    loaded: bool,
    busy: bool,
    polling: bool,
    /// The account whose name the field is editing; `None` adds a new one.
    renaming: Option<Uuid>,
    name: Entity<TextInput>,
    error: Option<String>,
}
impl AccountsUi {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            list: HarnessAccounts::default(),
            loaded: false,
            busy: false,
            polling: false,
            renaming: None,
            name: cx.new(|cx| {
                TextInput::new(window, cx)
                    .clear_on_escape()
                    .placeholder(tr!("accounts.name_placeholder"))
            }),
            error: None,
        }
    }
    pub(super) fn known(&self) -> &[HarnessAccountStatus] {
        &self.list.accounts
    }
    pub(super) fn name_input(&self) -> &Entity<TextInput> {
        &self.name
    }
}

/// A name for a login found on disk: who it belongs to, or its folder.
fn suggested_name(email: Option<&str>, directory: &std::path::Path) -> String {
    email
        .map(str::to_owned)
        .or_else(|| {
            let folder = directory.file_name()?.to_string_lossy();
            Some(folder.trim_start_matches('.').to_owned())
        })
        .unwrap_or_default()
        .chars()
        .take(60)
        .collect()
}

impl Waku {
    /// Load the list once, without holding up anything that is waiting.
    pub(super) fn ensure_accounts(&mut self, cx: &mut Context<Self>) {
        if !self.accounts.loaded {
            self.account_command(Rpc::ListHarnessAccounts, cx);
        }
    }

    pub(super) fn refresh_accounts(&mut self, cx: &mut Context<Self>) {
        self.account_command(Rpc::ListHarnessAccounts, cx);
    }

    fn account_command(&mut self, command: Rpc, cx: &mut Context<Self>) {
        if self.accounts.busy {
            return;
        }
        self.accounts.busy = true;
        let quiet = matches!(command, Rpc::ListHarnessAccounts);
        if !quiet {
            self.accounts.error = None;
        }
        let daemon = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { daemon.request(Uuid::nil(), Uuid::nil(), command) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.accounts.busy = false;
                match result {
                    Ok(waku_client::ResponsePayload::HarnessAccounts { accounts }) => {
                        this.accounts.loaded = true;
                        this.accounts.list = accounts;
                        this.drop_missing_accounts();
                        this.watch_account_sign_in(cx);
                    }
                    Ok(_) if quiet => {}
                    Ok(_) => this.accounts.error = Some(tr!("accounts.failed")),
                    // A background refresh retries on its own.
                    Err(_) if quiet => {}
                    Err(error) => this.accounts.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The harness finishes signing in on its own time, in the browser.
    fn watch_account_sign_in(&mut self, cx: &mut Context<Self>) {
        let waiting = |list: &HarnessAccounts| list.accounts.iter().any(|a| a.signing_in);
        if self.accounts.polling || !waiting(&self.accounts.list) {
            return;
        }
        self.accounts.polling = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SIGN_IN_POLL).await;
                let keep = this
                    .update(cx, |this, cx| {
                        if waiting(&this.accounts.list) {
                            this.account_command(Rpc::ListHarnessAccounts, cx);
                            true
                        } else {
                            this.accounts.polling = false;
                            // Whoever just signed in has different plan limits.
                            this.plan_usage_checked_at.clear();
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    /// A task that has not started yet can simply go back to the default.
    fn drop_missing_accounts(&mut self) {
        let list = &self.accounts.list.accounts;
        for session in &mut self.state.sessions {
            if session.account_id.is_some()
                && session.detail_loaded
                && session.messages.is_empty()
                && !list.iter().any(|account| account.id == session.account_id)
            {
                session.account_id = None;
            }
        }
    }

    pub(super) fn accounts_for(&self, provider: ProviderKind) -> Vec<HarnessAccountStatus> {
        self.accounts
            .list
            .accounts
            .iter()
            .filter(|account| account.provider == provider)
            .cloned()
            .collect()
    }

    /// The account chosen last for this harness, so the next task starts where
    /// the user left off. A removed account is never handed to a new task.
    pub(super) fn recent_account(&self, provider: ProviderKind) -> Option<Uuid> {
        let id = self.state.last_accounts.get(&provider).copied()?;
        let known = !self.accounts.loaded
            || self
                .accounts
                .list
                .accounts
                .iter()
                .any(|account| account.id == Some(id));
        known.then_some(id)
    }

    pub(super) fn account_label(&self, provider: ProviderKind, id: Option<Uuid>) -> String {
        if id.is_none() {
            return tr!("accounts.default");
        }
        self.accounts
            .list
            .accounts
            .iter()
            .find(|account| account.provider == provider && account.id == id)
            .map(|account| account.name.clone())
            .unwrap_or_else(|| tr!("accounts.removed"))
    }

    fn choose_account(&mut self, account: Option<Uuid>, cx: &mut Context<Self>) {
        let Some(session) = self.selected_session_mut() else {
            return;
        };
        if !session.messages.is_empty() || session.is_busy() || session.account_id == account {
            return;
        }
        session.account_id = account;
        let (id, provider) = (session.id, session.provider);
        match account {
            Some(account) => self.state.last_accounts.insert(provider, account),
            None => self.state.last_accounts.remove(&provider),
        };
        // A process warmed up for the previous account is signed in as it.
        self.reset_session_runtime(id);
        self.save();
        self.maybe_refresh_plan_usage(cx);
        cx.notify();
    }

    /// Which login runs this task. Absent while there is nothing to choose.
    pub(super) fn render_account_control(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.selected_session()?;
        let provider = session.provider;
        let selected = session.account_id;
        let accounts = self.accounts_for(provider);
        if accounts.len() < 2 && selected.is_none() {
            return None;
        }
        let theme = Theme::current(cx);
        let label = self.account_label(provider, selected);
        if !session.messages.is_empty() || !session.detail_loaded || session.is_busy() {
            return Some(
                div()
                    .id("composer-account")
                    .h(px(24.0))
                    .px(px(7.0))
                    .flex()
                    .items_center()
                    .max_w(px(180.0))
                    .truncate()
                    .text_color(theme.text_secondary)
                    .tooltip(Tooltip::text(tr!("accounts.fixed")))
                    .child(SharedString::from(label))
                    .into_any_element(),
            );
        }
        let weak = cx.entity().downgrade();
        let handle = self.menu_handle("composer-account-menu", cx);
        Some(dropdown_menu(
            MenuChip::new("composer-account")
                .label(label)
                .filled()
                .selected(handle.is_open()),
            "composer-account-menu",
            &handle,
            MenuAlign::AboveLeft,
            move |_| {
                accounts
                    .iter()
                    .map(|account| {
                        let weak = weak.clone();
                        let id = account.id;
                        MenuItem::new(account_choice(account), move |_, cx| {
                            let _ = weak.update(cx, |this, cx| this.choose_account(id, cx));
                        })
                        .selected(id == selected)
                    })
                    .collect()
            },
        ))
    }

    fn submit_account_name(&mut self, provider: ProviderKind, cx: &mut Context<Self>) {
        let name = self.accounts.name.read(cx).content().trim().to_owned();
        if name.is_empty() || self.accounts.busy {
            return;
        }
        let id = self.accounts.renaming.take();
        self.accounts.name.update(cx, |input, cx| input.clear(cx));
        self.account_command(
            Rpc::SaveHarnessAccount {
                id,
                provider,
                name,
                directory: None,
            },
            cx,
        );
    }

    /// Return in the name field acts on the harness whose settings are open.
    pub(super) fn submit_open_account_name(&mut self, cx: &mut Context<Self>) {
        if let Some(provider) = self
            .expanded_provider_settings
            .filter(|provider| ACCOUNT_PROVIDERS.contains(provider))
        {
            self.submit_account_name(provider, cx);
        }
    }

    /// Opening a harness's settings shows its current sign-ins.
    pub(super) fn open_account_settings(&mut self, cx: &mut Context<Self>) {
        self.accounts.renaming = None;
        self.accounts.error = None;
        self.accounts.name.update(cx, |input, cx| input.clear(cx));
        self.account_command(Rpc::ListHarnessAccounts, cx);
    }

    pub(super) fn render_account_settings(
        &self,
        provider: ProviderKind,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !ACCOUNT_PROVIDERS.contains(&provider) {
            return None;
        }
        let caption = |text: String| {
            div()
                .text_size(sp(12.5))
                .line_height(sp(16.0))
                .text_color(theme.text_tertiary)
                .child(SharedString::from(text))
        };
        let mut section = div()
            .mt(px(14.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(sp(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text)
                    .child(tr!("accounts.title")),
            )
            .child(caption(tr!(
                "accounts.description",
                provider = provider.short_name()
            )));
        for account in self.accounts_for(provider) {
            section = section.child(self.render_account_row(account, theme, cx));
        }
        for (index, found) in self
            .accounts
            .list
            .suggestions
            .iter()
            .filter(|found| found.provider == provider)
            .enumerate()
        {
            let directory = found.directory.clone();
            let name = suggested_name(found.email.as_deref(), &found.directory);
            section = section.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(sp(12.5))
                                    .text_color(theme.text_secondary)
                                    .child(SharedString::from(tr!("accounts.found", name = name))),
                            )
                            .child(caption(directory.display().to_string()).truncate()),
                    )
                    .child(self.control_button(
                        format!("account-found-{}-{index}", provider.id()),
                        tr!("accounts.use_found"),
                        cx,
                        move |this, _, cx| {
                            this.account_command(
                                Rpc::SaveHarnessAccount {
                                    id: None,
                                    provider,
                                    name: name.clone(),
                                    directory: Some(directory.clone()),
                                },
                                cx,
                            )
                        },
                    )),
            );
        }
        let renaming = self.accounts.renaming.is_some();
        section = section.child(
            div()
                .mt(px(4.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    TextField::new(
                        SharedString::from(format!("account-name-{}", provider.id())),
                        self.accounts.name.clone(),
                    )
                    .flex_1()
                    .max_w(px(300.0)),
                )
                .child(self.control_button(
                    format!("account-save-{}", provider.id()),
                    if renaming {
                        tr!("accounts.rename")
                    } else {
                        tr!("accounts.add")
                    },
                    cx,
                    move |this, _, cx| this.submit_account_name(provider, cx),
                ))
                .when(renaming, |row| {
                    row.child(self.control_button(
                        format!("account-rename-cancel-{}", provider.id()),
                        tr!("common.cancel"),
                        cx,
                        |this, _, cx| {
                            this.accounts.renaming = None;
                            this.accounts.name.update(cx, |input, cx| input.clear(cx));
                            cx.notify();
                        },
                    ))
                }),
        );
        if let Some(error) = &self.accounts.error {
            section = section.child(
                div()
                    .text_size(sp(12.5))
                    .text_color(theme.danger)
                    .child(SharedString::from(error.clone())),
            );
        }
        Some(section.into_any_element())
    }

    fn render_account_row(
        &self,
        account: HarnessAccountStatus,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let provider = account.provider;
        let id = account.id;
        let key = id.map_or_else(|| "default".to_owned(), |id| id.simple().to_string());
        let key = format!("{}-{key}", provider.id());
        let state = if account.signing_in {
            tr!("accounts.signing_in")
        } else if let Some(error) = &account.sign_in_error {
            error.clone()
        } else {
            match (&account.email, account.signed_in) {
                (Some(email), true) => email.clone(),
                (None, true) => tr!("accounts.signed_in"),
                (_, false) => tr!("accounts.signed_out"),
            }
        };
        let name = match id {
            Some(_) => account.name.clone(),
            None => tr!("accounts.default"),
        };
        let mut row = div().flex().items_center().gap(px(8.0)).child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(sp(12.5))
                        .text_color(theme.text)
                        .child(SharedString::from(name.clone())),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(sp(12.5))
                        .text_color(if account.sign_in_error.is_some() {
                            theme.danger
                        } else {
                            theme.text_tertiary
                        })
                        .child(SharedString::from(state)),
                ),
        );
        if account.signing_in {
            row = row.child(self.control_button(
                format!("account-cancel-{key}"),
                tr!("common.cancel"),
                cx,
                move |this, _, cx| {
                    this.account_command(
                        Rpc::CancelHarnessSignIn {
                            provider,
                            account_id: id,
                        },
                        cx,
                    )
                },
            ));
        } else if !account.signed_in {
            row = row.child(self.control_button(
                format!("account-sign-in-{key}"),
                tr!("accounts.sign_in"),
                cx,
                move |this, _, cx| {
                    this.account_command(
                        Rpc::SignInHarnessAccount {
                            provider,
                            account_id: id,
                        },
                        cx,
                    )
                },
            ));
        }
        if let Some(id) = id {
            row = row
                .child(self.control_button(
                    format!("account-rename-{key}"),
                    tr!("accounts.rename"),
                    cx,
                    move |this, window, cx| {
                        this.accounts.renaming = Some(id);
                        this.accounts
                            .name
                            .update(cx, |input, cx| input.set_content(name.clone(), cx));
                        let focus = this.accounts.name.read(cx).focus();
                        window.focus(&focus, cx);
                        cx.notify();
                    },
                ))
                .child(self.control_button(
                    format!("account-remove-{key}"),
                    tr!("accounts.remove"),
                    cx,
                    move |this, _, cx| {
                        if this.accounts.renaming == Some(id) {
                            this.accounts.renaming = None;
                            this.accounts.name.update(cx, |input, cx| input.clear(cx));
                        }
                        this.account_command(Rpc::RemoveHarnessAccount { id }, cx)
                    },
                ));
        }
        row.into_any_element()
    }
}

/// A menu row: the account's name, then who is signed in when that adds anything.
pub(super) fn account_choice(account: &HarnessAccountStatus) -> String {
    let name = match account.id {
        Some(_) => account.name.clone(),
        None => tr!("accounts.default"),
    };
    match &account.email {
        _ if !account.signed_in => format!("{name} · {}", tr!("accounts.signed_out")),
        Some(email) if *email != name => format!("{name} · {email}"),
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_found_login_is_named_after_its_owner_or_folder() {
        let folder = std::path::Path::new("/home/me/.claude-work");
        assert_eq!(
            suggested_name(Some("me@example.com"), folder),
            "me@example.com"
        );
        assert_eq!(suggested_name(None, folder), "claude-work");
    }
}
