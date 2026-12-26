//! The user's own Token Factory sandbox: an image Ion builds in their project,
//! with their key. Optional; local work never needs it.
use super::*;

#[derive(Default)]
pub(super) struct SandboxUi {
    /// The image Ion built in the user's own project.
    pub(super) target: Option<String>,
    /// Progress while that image is being prepared.
    pub(super) progress: Option<String>,
    pub(super) error: Option<String>,
    checking: bool,
}

impl Waku {
    pub(super) fn refresh_sandbox(&mut self, cx: &mut Context<Self>) {
        if self.sandbox.checking || self.sandbox.progress.is_some() {
            return;
        }
        self.sandbox.checking = true;
        cx.spawn(async move |this, cx| {
            let target = cx
                .background_executor()
                .spawn(async {
                    crate::credentials::CredentialService::global()
                        .personal_sandbox_target()
                        .ok()
                        .flatten()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.sandbox.checking = false;
                if this.sandbox.target != target {
                    this.sandbox.target = target;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn prepare_personal_sandbox(&mut self, cx: &mut Context<Self>) {
        if self.sandbox.progress.is_some() {
            return;
        }
        self.sandbox.progress = Some("Starting".into());
        self.sandbox.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (sender, receiver) = smol::channel::unbounded::<String>();
            let work = cx.background_executor().spawn(async move {
                crate::credentials::CredentialService::global().prepare_personal_sandbox(&|step| {
                    let _ = sender.try_send(step.to_owned());
                })
            });
            while let Ok(step) = receiver.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.sandbox.progress = Some(step);
                    cx.notify();
                });
            }
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.sandbox.progress = None;
                match result {
                    Ok(target) => {
                        this.sandbox.target = Some(target);
                        if !this.state.nebius_sandbox_enabled() {
                            this.state.set_nebius_sandbox_enabled(true);
                            this.save();
                        }
                    }
                    Err(error) => this.sandbox.error = Some(format!("{error:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
