//! Copying the databases saved while the app was still called Waku.
//! See `ion_protocol::old_name` for the other files.

use std::fs;
use std::path::Path;

use anyhow::Context as _;
use rusqlite::{Connection, OpenFlags};

use ion_protocol::old_name::{REFERENCES, bring_over_files, data_folders};

/// Bring over everything from an earlier version, before anything is opened.
pub fn bring_over() -> anyhow::Result<()> {
    bring_over_files();
    match data_folders() {
        Some((old, new)) => bring_over_databases(&old, &new),
        None => Ok(()),
    }
}

fn bring_over_databases(old: &Path, new: &Path) -> anyhow::Result<()> {
    // The task database goes last: once it is there, nothing is copied again.
    let tasks = "app.db";
    if new.join(tasks).exists() || !old.join(tasks).exists() {
        return Ok(());
    }
    fs::create_dir_all(new)?;
    for entry in fs::read_dir(old)?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".db") && name != tasks {
            copy_database(old, new, &name)?;
        }
    }
    copy_database(old, new, tasks)
}

fn copy_database(old: &Path, new: &Path, name: &str) -> anyhow::Result<()> {
    let target = new.join(name);
    if target.exists() {
        return Ok(());
    }
    let arriving = new.join(format!(".{name}.arriving"));
    let _ = fs::remove_file(&arriving);
    let copy = || -> anyhow::Result<()> {
        // SQLite writes the copy itself, so an old version that is still
        // running cannot leave it half written.
        let source = Connection::open_with_flags(old.join(name), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        source.busy_timeout(std::time::Duration::from_secs(5))?;
        source.execute("VACUUM INTO ?1", [arriving.to_string_lossy()])?;
        drop(source);
        let copied = Connection::open(&arriving)?;
        use_new_references(&copied)?;
        copied.close().map_err(|(_, error)| error)?;
        fs::rename(&arriving, &target)?;
        Ok(())
    };
    let Err(error) = copy() else {
        return Ok(());
    };
    let _ = fs::remove_file(&arriving);
    // A damaged database cannot be rewritten. Take it as it is, which is what
    // the earlier version was opening too.
    eprintln!("ion copies {name} from the earlier version unchanged: {error:#}");
    let log = format!("{name}-wal");
    if old.join(&log).exists() {
        fs::copy(old.join(&log), new.join(&log))?;
    }
    fs::copy(old.join(name), &target)
        .map(drop)
        .with_context(|| format!("could not bring over {name} from the earlier version"))
}

/// Saved images, attachments and checkpoints are named inside the task data.
fn use_new_references(copied: &Connection) -> rusqlite::Result<()> {
    for (table, column) in [("session_details", "data"), ("messages", "attachments")] {
        let known: bool = copied.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            [table, column],
            |row| row.get(0),
        )?;
        if !known {
            continue;
        }
        for (before, after) in REFERENCES {
            copied.execute(
                &format!(
                    "UPDATE {table} SET {column} = replace({column}, ?1, ?2)
                     WHERE instr({column}, ?1) > 0"
                ),
                [before, after],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_database_in_use_arrives_complete_with_new_references() {
        let folder =
            std::env::temp_dir().join(format!("ion-old-database-{}", uuid::Uuid::new_v4()));
        let (old, new) = (folder.join("Waku"), folder.join("ion"));
        fs::create_dir_all(&old).unwrap();
        // Still open, with its newest rows only in the write-ahead log.
        let running = Connection::open(old.join("app.db")).unwrap();
        running
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA wal_autocheckpoint = 0;
                 CREATE TABLE session_details (id TEXT, data TEXT);
                 CREATE TABLE messages (id TEXT, content TEXT, attachments TEXT);
                 INSERT INTO session_details VALUES
                   ('one', '{\"image\":\"waku-blob:ab.png\",\"git_ref\":\"refs/waku/session-1-turn-1\"}');
                 INSERT INTO messages VALUES
                   ('two', 'about waku-blob: names', '[\"waku-attachment:7\"]');",
            )
            .unwrap();
        let other = Connection::open(old.join("ion-control.db")).unwrap();
        other
            .execute_batch("CREATE TABLE records (id TEXT); INSERT INTO records VALUES ('kept');")
            .unwrap();

        bring_over_databases(&old, &new).unwrap();

        let copied = Connection::open(new.join("app.db")).unwrap();
        let text = |sql: &str| {
            copied
                .query_row(sql, [], |row| row.get::<_, String>(0))
                .unwrap()
        };
        assert_eq!(
            text("SELECT data FROM session_details"),
            r#"{"image":"ion-blob:ab.png","git_ref":"refs/ion/session-1-turn-1"}"#
        );
        assert_eq!(
            text("SELECT attachments FROM messages"),
            r#"["ion-attachment:7"]"#
        );
        // What people wrote is not touched.
        assert_eq!(
            text("SELECT content FROM messages"),
            "about waku-blob: names"
        );
        let other = Connection::open(new.join("ion-control.db")).unwrap();
        assert_eq!(
            other
                .query_row("SELECT id FROM records", [], |row| row.get::<_, String>(0))
                .unwrap(),
            "kept"
        );
        // The old one is unchanged, and a second start copies nothing.
        assert!(
            running
                .query_row("SELECT data FROM session_details", [], |row| row
                    .get::<_, String>(0))
                .unwrap()
                .contains("waku-blob:")
        );
        copied.execute("DELETE FROM messages", []).unwrap();
        drop((copied, other));
        bring_over_databases(&old, &new).unwrap();
        let copied = Connection::open(new.join("app.db")).unwrap();
        assert_eq!(
            copied
                .query_row("SELECT count(*) FROM messages", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
        drop((copied, running));
        let _ = fs::remove_dir_all(folder);
    }
}
