//! A note for a new agent that takes over a conversation it cannot read.
//! A conversation belongs to one harness and one account, so continuing with
//! another starts a fresh task in the same folder, opened with this note.
use crate::model::{AgentSession, MessageRole};

const REQUEST_LIMIT: usize = 1_500;
const REPLY_LIMIT: usize = 4_000;
const RECENT_REQUESTS: usize = 3;
const FILE_LIMIT: usize = 40;

fn shorten(text: &str, limit: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let kept: String = text.chars().take(limit).collect();
    format!("{} […]", kept.trim_end())
}

/// Plain text the user can read and change before sending. Nothing here is
/// sent on its own.
pub fn handoff_note(source: &AgentSession) -> String {
    let requests: Vec<&str> = source
        .messages
        .iter()
        .filter(|message| message.role == MessageRole::User)
        .map(|message| {
            message
                .display_content
                .as_ref()
                .unwrap_or(&message.content)
                .trim()
        })
        .filter(|text| !text.is_empty())
        .collect();
    let reply = source
        .messages
        .iter()
        .rev()
        .find(|message| {
            message.role == MessageRole::Assistant && !message.content.trim().is_empty()
        })
        .map(|message| message.content.as_str());
    let mut files: Vec<&str> = source
        .turns
        .iter()
        .filter_map(|turn| turn.checkpoint.as_ref())
        .flat_map(|checkpoint| checkpoint.files.iter())
        .map(|file| file.path.as_str())
        .collect();
    files.sort_unstable();
    files.dedup();

    let mut note = format!(
        "Continue this work. It was started with {} in this same folder, and you cannot see that conversation.",
        source.provider.display_name()
    );
    if let Some(first) = requests.first() {
        note.push_str("\n\nOriginal request:\n");
        note.push_str(&shorten(first, REQUEST_LIMIT));
    }
    let later = requests.iter().skip(1).rev().take(RECENT_REQUESTS);
    let later: Vec<String> = later
        .rev()
        .map(|text| format!("- {}", shorten(text, REQUEST_LIMIT / 2)))
        .collect();
    if !later.is_empty() {
        note.push_str("\n\nLatest follow-ups:\n");
        note.push_str(&later.join("\n"));
    }
    if let Some(reply) = reply {
        note.push_str("\n\nLast reply from the previous agent:\n");
        note.push_str(&shorten(reply, REPLY_LIMIT));
    }
    if !files.is_empty() {
        note.push_str("\n\nFiles changed so far:\n");
        for file in files.iter().take(FILE_LIMIT) {
            note.push_str(&format!("- {file}\n"));
        }
        if files.len() > FILE_LIMIT {
            note.push_str(&format!("- and {} more\n", files.len() - FILE_LIMIT));
        }
    }
    let note = note.trim_end();
    format!(
        "{note}\n\nThe previous agent may have stopped partway. Check the current files before you continue."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProviderKind;
    use uuid::Uuid;

    fn session() -> AgentSession {
        AgentSession::new(Uuid::new_v4(), ProviderKind::Claude)
    }

    #[test]
    fn the_note_carries_the_request_the_latest_follow_ups_and_the_last_reply() {
        let mut source = session();
        source.push_message(MessageRole::User, "Add login");
        source.push_message(MessageRole::Assistant, "Started on the form");
        for follow_up in ["one", "two", "three", "four"] {
            source.push_message(MessageRole::User, follow_up);
        }
        source.push_message(MessageRole::Assistant, "The form works; tests are missing");
        source.push_message(MessageRole::Assistant, "  ");
        let note = handoff_note(&source);
        assert!(note.contains("Claude"));
        assert!(note.contains("Original request:\nAdd login"));
        assert!(!note.contains("- one"), "only recent follow-ups are useful");
        assert!(note.contains("- two\n- three\n- four"));
        assert!(note.contains("tests are missing"));
        assert!(!note.contains("Started on the form"));
        assert!(!note.contains("Files changed"));
    }

    #[test]
    fn the_note_stays_short_and_lists_each_changed_file_once() {
        let mut source = session();
        source.push_message(MessageRole::User, "語".repeat(10_000));
        source.push_message(MessageRole::Assistant, "x".repeat(100_000));
        let files: Vec<_> = (0..60)
            .map(|n| serde_json::json!({"path":format!("src/{n:02}.rs"),"kind":"modified","additions":1,"deletions":0}))
            .collect();
        let turn = |count| {
            serde_json::json!({"id":Uuid::new_v4(),"turn_count":count,"status":"completed","started_at":1,"completed_at":2,
            "checkpoint":{"turn_count":count,"git_ref":"r","status":"ready","files":files,"created_at":1}})
        };
        source.turns = serde_json::from_value(serde_json::json!([turn(1), turn(2)])).unwrap();
        let note = handoff_note(&source);
        assert!(note.chars().count() < 8_000);
        assert_eq!(note.matches("src/00.rs").count(), 1);
        assert!(note.contains("- and 20 more"));
    }
}
