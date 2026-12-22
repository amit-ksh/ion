//! One question to an installed harness, answered in text. It runs in an empty
//! folder and stops at the first request for access, so nothing is changed.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use waku_protocol::model::{DriverEvent, ProviderKind};

use crate::driver::DriverHandle;
use crossbeam_channel::Receiver;

const MAX_ANSWER: usize = 256 * 1024;

pub(crate) fn answer(
    provider: ProviderKind,
    handle: &DriverHandle,
    events: &Receiver<DriverEvent>,
    prompt: String,
    cancelled: &AtomicBool,
    timeout: Duration,
) -> Result<String> {
    let name = provider.display_name();
    let deadline = Instant::now() + timeout;
    let mut text = String::new();
    let mut reason = None;
    handle.prompt(prompt);
    loop {
        if cancelled.load(Ordering::Acquire) || Instant::now() >= deadline {
            handle.cancel();
            bail!("{name} did not answer in time. Try again, or choose another harness");
        }
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(DriverEvent::TextDelta(delta)) => {
                text.push_str(&delta);
                if text.len() > MAX_ANSWER {
                    handle.cancel();
                    bail!("{name} answered with too much text");
                }
            }
            Ok(DriverEvent::Permission { .. } | DriverEvent::UserInputRequested { .. }) => {
                handle.cancel();
                bail!("{name} asked for access instead of answering. Try again");
            }
            Ok(DriverEvent::Error(error)) => reason = Some(error),
            Ok(DriverEvent::TurnFinished { success: true, .. }) if !text.trim().is_empty() => {
                return Ok(text);
            }
            Ok(DriverEvent::TurnFinished { .. } | DriverEvent::ProcessExited) => bail!(
                "{}",
                reason.unwrap_or_else(|| format!("{name} stopped without an answer"))
            ),
            Ok(_) => {}
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => bail!(
                "{}",
                reason.unwrap_or_else(|| format!("{name} stopped without an answer"))
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{DriverControl, DriverEventSender};
    use std::sync::Arc;

    struct Script(DriverEventSender, Vec<DriverEvent>);
    impl DriverControl for Script {
        fn prompt(&self, _: String) {
            for event in &self.1 {
                self.0.send(event.clone()).unwrap();
            }
        }
        fn cancel(&self) {}
        fn respond(&self, _: String, _: String) {}
        fn rollback(&self, _: usize) -> Result<Option<waku_protocol::model::ProviderResumeCursor>> {
            Ok(None)
        }
    }
    fn ask(script: Vec<DriverEvent>) -> Result<String> {
        let (events, receiver) = crate::driver::test_event_channel();
        let handle = DriverHandle::from_control(Arc::new(Script(events, script)));
        answer(
            ProviderKind::Claude,
            &handle,
            &receiver,
            "question".into(),
            &AtomicBool::new(false),
            Duration::from_secs(1),
        )
    }
    fn end(success: bool) -> DriverEvent {
        DriverEvent::TurnFinished {
            success,
            summary: None,
        }
    }

    #[test]
    fn only_a_finished_answer_is_returned() {
        let delta = |text: &str| DriverEvent::TextDelta(text.into());
        assert_eq!(ask(vec![delta("a"), delta("b"), end(true)]).unwrap(), "ab");
        assert!(ask(vec![end(true)]).is_err());
        let error = ask(vec![DriverEvent::Error("Not signed in".into()), end(false)]);
        assert_eq!(error.unwrap_err().to_string(), "Not signed in");
        let asked = ask(vec![
            delta("I will edit"),
            DriverEvent::Permission {
                request_id: "1".into(),
                title: "Edit".into(),
                detail: String::new(),
                options: vec![],
            },
        ]);
        assert!(asked.unwrap_err().to_string().contains("asked for access"));
        assert!(ask(vec![]).unwrap_err().to_string().contains("in time"));
    }
}
