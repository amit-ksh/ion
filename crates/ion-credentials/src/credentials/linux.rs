use anyhow::{Context as _, Result, bail};
use std::io::{self, Write};
use std::process::{Command, Stdio};

/// Servers often have no keyring. Every value is saved through this program,
/// so without it there is nothing to read or delete, and work goes on.
fn when_installed<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

pub fn set(account: &str, value: &str) -> Result<()> {
    let child = Command::new("secret-tool")
        .args([
            "store",
            "--label=ion credential",
            "app",
            "ion",
            "account",
            account,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = when_installed(child)?.context(
        "Keys are kept in the system keyring. Install secret-tool (package libsecret-tools) first",
    )?;
    child
        .stdin
        .take()
        .context("secret-tool stdin")?
        .write_all(value.as_bytes())?;
    if !child.wait()?.success() {
        bail!("Secret Service unavailable")
    }
    Ok(())
}
pub fn get(account: &str) -> Result<Option<String>> {
    let output = Command::new("secret-tool")
        .args(["lookup", "app", "ion", "account", account])
        .stderr(Stdio::null())
        .output();
    let Some(output) = when_installed(output)? else {
        return Ok(None);
    };
    if !output.status.success() {
        return Ok(None);
    }
    Ok(Some(
        String::from_utf8(output.stdout)?
            .trim_end_matches('\n')
            .to_owned(),
    ))
}
pub fn delete(account: &str) -> Result<()> {
    let status = Command::new("secret-tool")
        .args(["clear", "app", "ion", "account", account])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if when_installed(status)?.is_some_and(|status| !status.success()) {
        bail!("Secret Service unavailable")
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_without_a_keyring_has_nothing_saved_but_other_failures_are_reported() {
        let missing = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(when_installed::<()>(Err(missing)).unwrap(), None);
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(when_installed::<()>(Err(denied)).is_err());
        assert_eq!(when_installed(Ok(7)).unwrap(), Some(7));
    }
}
