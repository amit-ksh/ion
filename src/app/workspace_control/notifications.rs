//! Which system notifications the user wants. The daemon keeps the choice, so
//! every client on it agrees.
use super::*;
use waku_client::inbox::NotificationPolicy;

#[derive(Default)]
pub(super) struct NotificationUi {
    policy: NotificationPolicy,
    revision: u64,
    loaded: bool,
    busy: bool,
}

fn label(policy: NotificationPolicy) -> String {
    match policy {
        NotificationPolicy::All => tr!("notifications.all"),
        NotificationPolicy::IssuesOnly => tr!("notifications.issues"),
        NotificationPolicy::Off => tr!("notifications.off"),
    }
}

impl Waku {
    pub(super) fn refresh_notification_policy(&mut self, cx: &mut Context<Self>) {
        self.notification_request(Rpc::LoadInbox, cx);
    }
    fn notification_request(&mut self, command: Rpc, cx: &mut Context<Self>) {
        if self.control_ui.notifications.busy {
            return;
        }
        self.control_ui.notifications.busy = true;
        let change = !matches!(command, Rpc::LoadInbox);
        let client = self.daemon.client();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.request(Uuid::nil(), Uuid::nil(), command) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let ui = &mut this.control_ui.notifications;
                ui.busy = false;
                match result {
                    Ok(ResponsePayload::Inbox { snapshot }) => {
                        let changed = !ui.loaded || ui.policy != snapshot.notification_policy;
                        ui.policy = snapshot.notification_policy;
                        ui.revision = snapshot.revision;
                        ui.loaded = true;
                        if changed {
                            cx.notify();
                        }
                    }
                    // The next refresh tries again on its own.
                    _ if !change => {}
                    _ => {
                        this.show_toast(tr!("notifications.failed"));
                        this.refresh_notification_policy(cx);
                    }
                }
            });
        })
        .detach();
    }
    pub(in crate::app) fn allows_task_notification(&self, needs_attention: bool) -> bool {
        let ui = &self.control_ui.notifications;
        ui.loaded && ui.policy.allows(needs_attention)
    }
    pub(in crate::app) fn render_notification_choice(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::current(cx);
        let selected = self.control_ui.notifications.policy;
        let weak = cx.entity().downgrade();
        let menu = self.menu_handle("notification-policy", cx);
        dropdown_menu(
            self.control_button("notification-policy", label(selected), cx, |_, _, _| {})
                .child(icon("icons/chevron-down.svg", 12.0, theme.text_secondary)),
            "notification-policy-menu",
            &menu,
            MenuAlign::BelowRight,
            move |_| {
                [
                    NotificationPolicy::All,
                    NotificationPolicy::IssuesOnly,
                    NotificationPolicy::Off,
                ]
                .into_iter()
                .map(|policy| {
                    let weak = weak.clone();
                    MenuItem::new(label(policy), move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            let ui = &this.control_ui.notifications;
                            if !ui.loaded {
                                return this.refresh_notification_policy(cx);
                            }
                            let expected_revision = ui.revision;
                            this.notification_request(
                                Rpc::SetNotificationPolicy {
                                    expected_revision,
                                    policy,
                                },
                                cx,
                            );
                        });
                    })
                    .selected(policy == selected)
                })
                .collect()
            },
        )
    }
}
