//! Several sign-ins for one harness. Each account is a configuration folder the
//! harness already understands; Ion only tells the harness which one to use.
//! Logins are never copied, and no token leaves the harness's own files.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use parking_lot::Mutex;
use serde_json::Value;
use uuid::Uuid;
use waku_protocol::accounts::{
    ACCOUNT_PROVIDERS, HarnessAccount, HarnessAccountStatus, HarnessAccountSuggestion,
    HarnessAccounts,
};
use waku_protocol::model::ProviderKind;
use waku_protocol::settings::DaemonSettings;

const MAX_ACCOUNTS: usize = 32;
/// Long enough to finish a browser sign-in with two-step verification.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

fn variable(provider: ProviderKind) -> Option<&'static str> {
    match provider {
        ProviderKind::Claude => Some("CLAUDE_CONFIG_DIR"),
        ProviderKind::Codex => Some("CODEX_HOME"),
        _ => None,
    }
}
fn folder(provider: ProviderKind) -> &'static str {
    match provider {
        ProviderKind::Codex => ".codex",
        _ => ".claude",
    }
}
/// Variables that would sign the harness in as someone else.
fn overrides(provider: ProviderKind) -> &'static [&'static str] {
    match provider {
        ProviderKind::Claude => &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ],
        ProviderKind::Codex => &["OPENAI_API_KEY", "CODEX_API_KEY"],
        _ => &[],
    }
}

/// Run `command` as the chosen account. `None` leaves the harness's own login.
pub(crate) fn apply(command: &mut Command, provider: ProviderKind, home: Option<&Path>) {
    let (Some(variable), Some(home)) = (variable(provider), home) else {
        return;
    };
    command.env(variable, home);
    for name in overrides(provider) {
        command.env_remove(name);
    }
}

/// The folder for a saved account, or `None` for the harness's own login.
pub(crate) fn home(
    settings: &DaemonSettings,
    provider: ProviderKind,
    account: Option<Uuid>,
) -> Result<Option<PathBuf>> {
    let Some(id) = account else {
        return Ok(None);
    };
    let account = settings
        .harness_accounts
        .iter()
        .find(|a| a.id == id && a.provider == provider)
        .with_context(|| {
            format!(
                "The {} account chosen here is no longer in Settings. Add it again or choose another account",
                provider.display_name()
            )
        })?;
    ensure!(
        account.directory.is_dir(),
        "The folder for the {} account \"{}\" is missing: {}",
        provider.display_name(),
        account.name,
        account.directory.display()
    );
    Ok(Some(account.directory.clone()))
}

/// The folder a harness uses on its own, honouring the user's environment.
pub(crate) fn default_home(provider: ProviderKind) -> Option<PathBuf> {
    variable(provider)
        .and_then(std::env::var_os)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(folder(provider))))
}

/// Every folder that may hold this harness's sessions, the default first.
pub(crate) fn homes(settings: &DaemonSettings, provider: ProviderKind) -> Vec<PathBuf> {
    let mut homes: Vec<PathBuf> = default_home(provider).into_iter().collect();
    for account in &settings.harness_accounts {
        if account.provider == provider && !homes.contains(&account.directory) {
            homes.push(account.directory.clone());
        }
    }
    homes
}

/// Extra Claude folders. Its conversations are plain files that drivers, titles
/// and forks look up by session id, far from the settings store.
static CLAUDE_HOMES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
pub(crate) fn claude_homes() -> Vec<PathBuf> {
    CLAUDE_HOMES.lock().clone()
}
/// Call whenever the settings load or change.
pub(crate) fn publish(settings: &DaemonSettings) {
    *CLAUDE_HOMES.lock() = settings
        .harness_accounts
        .iter()
        .filter(|account| account.provider == ProviderKind::Claude)
        .map(|account| account.directory.clone())
        .collect();
}

fn read_json(path: &Path) -> Option<Value> {
    // Claude keeps per-project state in the same file, so it can be large.
    let bounded = std::fs::metadata(path).ok()?.len() <= 64 * 1024 * 1024;
    bounded
        .then(|| serde_json::from_slice(&std::fs::read(path).ok()?).ok())
        .flatten()
}
fn email(provider: ProviderKind, home: &Path) -> Option<String> {
    let found = match provider {
        ProviderKind::Claude => {
            // The default login keeps this file beside its folder instead of in it.
            let own = home.join(".claude.json");
            let path = if own.exists() {
                own
            } else if dirs::home_dir().is_some_and(|user| user.join(".claude") == home) {
                dirs::home_dir()?.join(".claude.json")
            } else {
                return None;
            };
            read_json(&path)?
                .pointer("/oauthAccount/emailAddress")?
                .as_str()?
                .to_owned()
        }
        ProviderKind::Codex => {
            use base64::Engine;
            let auth = read_json(&home.join("auth.json"))?;
            let claims = auth
                .pointer("/tokens/id_token")?
                .as_str()?
                .split('.')
                .nth(1)?;
            let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(claims.trim_end_matches('='))
                .ok()?;
            serde_json::from_slice::<Value>(&claims).ok()?["email"]
                .as_str()?
                .to_owned()
        }
        _ => return None,
    };
    (!found.is_empty() && found.len() <= 320 && !found.chars().any(char::is_control))
        .then_some(found)
}
fn has_login(provider: ProviderKind, home: &Path) -> bool {
    match provider {
        // macOS keeps this one in the keychain, so the recorded account counts too.
        ProviderKind::Claude => {
            home.join(".credentials.json").is_file() || email(provider, home).is_some()
        }
        ProviderKind::Codex => home.join("auth.json").is_file(),
        _ => false,
    }
}

/// Whether a harness would certainly refuse to work for lack of a login. Any
/// other way to sign in that its settings or environment mention counts as one,
/// because refusing work that would have run is worse than a late error.
pub(crate) fn signed_out(provider: ProviderKind, account: Option<&Path>) -> bool {
    let environment = overrides(provider)
        .iter()
        .chain(&[
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
            "CLAUDE_CODE_USE_FOUNDRY",
        ])
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));
    if variable(provider).is_none() || (account.is_none() && environment) {
        return false;
    }
    let Some(home) = account
        .map(Path::to_path_buf)
        .or_else(|| default_home(provider))
    else {
        return false;
    };
    let (file, others): (_, &[&str]) = match provider {
        ProviderKind::Claude => (
            "settings.json",
            &["apiKeyHelper", "ANTHROPIC_", "CLAUDE_CODE_"],
        ),
        _ => (
            "config.toml",
            &["model_provider", "cli_auth_credentials_store"],
        ),
    };
    let configured = std::fs::read_to_string(home.join(file))
        .is_ok_and(|text| others.iter().any(|name| text.contains(name)));
    !configured && !has_login(provider, &home)
}

/// Sibling folders such as `~/.claude-work` that already hold a login.
fn suggestions(settings: &DaemonSettings, user: &Path) -> Vec<HarnessAccountSuggestion> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(user) else {
        return found;
    };
    let names: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    for provider in ACCOUNT_PROVIDERS {
        let known = homes(settings, provider);
        for path in &names {
            let named = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix(folder(provider)))
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '_', '.']));
            if named && path.is_dir() && !known.contains(path) && has_login(provider, path) {
                found.push(HarnessAccountSuggestion {
                    provider,
                    directory: path.clone(),
                    email: email(provider, path),
                });
            }
        }
    }
    found.sort_by(|a, b| a.directory.cmp(&b.directory));
    found.truncate(MAX_ACCOUNTS);
    found
}

type Key = (ProviderKind, Option<Uuid>);
#[derive(Default)]
struct SignIn {
    running: bool,
    error: Option<String>,
    cancelled: Arc<AtomicBool>,
}
/// Open browser sign-ins. Each harness owns the flow and writes its own files.
#[derive(Clone, Default)]
pub(crate) struct SignIns(Arc<Mutex<HashMap<Key, SignIn>>>);

impl SignIns {
    pub(crate) fn start(
        &self,
        binary: PathBuf,
        provider: ProviderKind,
        account: Option<Uuid>,
        home: Option<PathBuf>,
    ) -> Result<()> {
        let arguments: &[&str] = match provider {
            ProviderKind::Claude => &["auth", "login"],
            ProviderKind::Codex => &["login"],
            _ => bail!("{} manages its own sign-in", provider.display_name()),
        };
        let key = (provider, account);
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut open = self.0.lock();
            ensure!(
                !open.get(&key).is_some_and(|sign_in| sign_in.running),
                "This account's sign-in is already open in the browser"
            );
            open.insert(
                key,
                SignIn {
                    running: true,
                    error: None,
                    cancelled: cancelled.clone(),
                },
            );
        }
        let table = self.0.clone();
        let spawned = std::thread::Builder::new()
            .name("ion-account-sign-in".into())
            .spawn(move || {
                let mut command = crate::command_env::command(&binary);
                command.args(arguments);
                apply(&mut command, provider, home.as_deref());
                let result =
                    crate::team_process::sign_in_process(&mut command, &cancelled, SIGN_IN_TIMEOUT);
                if let Some(sign_in) = table.lock().get_mut(&key) {
                    sign_in.running = false;
                    // The harness's own output can carry a code or token, so it stays out.
                    sign_in.error = match result {
                        _ if cancelled.load(Ordering::Acquire) => None,
                        Ok(()) => None,
                        Err(_) => Some(format!(
                            "{} did not finish signing in. Try again, or sign in from a terminal",
                            provider.display_name()
                        )),
                    };
                }
            });
        if let Err(error) = spawned {
            self.0.lock().remove(&key);
            return Err(error).context("Could not open the sign-in");
        }
        Ok(())
    }
    pub(crate) fn cancel(&self, provider: ProviderKind, account: Option<Uuid>) {
        if let Some(sign_in) = self.0.lock().get(&(provider, account)) {
            sign_in.cancelled.store(true, Ordering::Release);
        }
    }
    fn state(&self, key: Key) -> (bool, Option<String>) {
        self.0
            .lock()
            .get(&key)
            .map(|sign_in| (sign_in.running, sign_in.error.clone()))
            .unwrap_or_default()
    }
}

pub(crate) fn list(settings: &DaemonSettings, sign_ins: &SignIns) -> HarnessAccounts {
    let status = |provider, id: Option<Uuid>, name: String, directory: PathBuf| {
        let (signing_in, sign_in_error) = sign_ins.state((provider, id));
        HarnessAccountStatus {
            id,
            provider,
            name,
            email: email(provider, &directory),
            signed_in: has_login(provider, &directory),
            directory,
            signing_in,
            sign_in_error,
        }
    };
    let mut accounts = Vec::new();
    for provider in ACCOUNT_PROVIDERS {
        if let Some(home) = default_home(provider) {
            accounts.push(status(provider, None, "Default".into(), home));
        }
        for account in &settings.harness_accounts {
            if account.provider == provider {
                accounts.push(status(
                    provider,
                    Some(account.id),
                    account.name.clone(),
                    account.directory.clone(),
                ));
            }
        }
    }
    HarnessAccounts {
        accounts,
        suggestions: dirs::home_dir()
            .map(|user| suggestions(settings, &user))
            .unwrap_or_default(),
    }
}

/// Add an account, or rename one. A new account without a folder gets an empty
/// one under `root`, ready for the harness to sign in to.
pub(crate) fn save(
    settings: &mut DaemonSettings,
    root: &Path,
    id: Option<Uuid>,
    provider: ProviderKind,
    name: &str,
    directory: Option<PathBuf>,
) -> Result<Uuid> {
    ensure!(
        ACCOUNT_PROVIDERS.contains(&provider),
        "{} supports one account",
        provider.display_name()
    );
    let name = name.trim();
    ensure!(
        !name.is_empty() && name.chars().count() <= 60 && !name.chars().any(char::is_control),
        "Give the account a name of at most 60 characters"
    );
    ensure!(
        !name.eq_ignore_ascii_case("default")
            && !settings.harness_accounts.iter().any(|a| {
                Some(a.id) != id && a.provider == provider && a.name.eq_ignore_ascii_case(name)
            }),
        "Another {} account already uses this name",
        provider.display_name()
    );
    if let Some(id) = id {
        ensure!(
            directory.is_none(),
            "An account keeps its folder. Add another account to use a different one"
        );
        let account = settings
            .harness_accounts
            .iter_mut()
            .find(|a| a.id == id && a.provider == provider)
            .context("This account no longer exists")?;
        account.name = name.to_owned();
        return Ok(id);
    }
    ensure!(
        settings.harness_accounts.len() < MAX_ACCOUNTS,
        "Remove an account before adding another"
    );
    let id = Uuid::new_v4();
    let directory = match directory {
        Some(directory) => {
            ensure!(
                directory.is_absolute() && directory.is_dir(),
                "Choose an existing folder"
            );
            ensure!(
                !homes(settings, provider).contains(&directory),
                "This folder is already in use by another account"
            );
            directory
        }
        None => {
            let directory =
                root.join("accounts")
                    .join(format!("{}-{}", provider.id(), id.simple()));
            std::fs::create_dir_all(&directory).with_context(|| {
                format!(
                    "Could not create the account folder {}",
                    directory.display()
                )
            })?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
            }
            directory
        }
    };
    settings.harness_accounts.push(HarnessAccount {
        id,
        provider,
        name: name.to_owned(),
        directory,
    });
    Ok(id)
}

/// Forget an account. Its folder and login stay where they are.
pub(crate) fn remove(settings: &mut DaemonSettings, id: Uuid) -> Result<()> {
    let before = settings.harness_accounts.len();
    settings.harness_accounts.retain(|a| a.id != id);
    ensure!(
        settings.harness_accounts.len() < before,
        "This account no longer exists"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);
    impl Folder {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("ion-accounts-{}", Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn login(&self, name: &str, email: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join(".credentials.json"), "{}").unwrap();
            std::fs::write(
                path.join(".claude.json"),
                serde_json::json!({"oauthAccount":{"emailAddress":email}}).to_string(),
            )
            .unwrap();
            path
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_new_account_gets_its_own_empty_folder_and_keeps_it_when_renamed() {
        let root = Folder::new();
        let mut settings = DaemonSettings::default();
        let id = save(
            &mut settings,
            &root.0,
            None,
            ProviderKind::Claude,
            " Work ",
            None,
        )
        .unwrap();
        let folder = home(&settings, ProviderKind::Claude, Some(id))
            .unwrap()
            .unwrap();
        assert!(folder.starts_with(&root.0));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        save(
            &mut settings,
            &root.0,
            Some(id),
            ProviderKind::Claude,
            "Client",
            None,
        )
        .unwrap();
        assert_eq!(settings.harness_accounts[0].name, "Client");
        assert_eq!(settings.harness_accounts[0].directory, folder);
        remove(&mut settings, id).unwrap();
        assert!(folder.is_dir(), "removing an account must keep its login");
        assert!(home(&settings, ProviderKind::Claude, Some(id)).is_err());
        assert!(remove(&mut settings, id).is_err());
    }

    #[test]
    fn accounts_reject_unclear_names_shared_folders_and_other_harnesses() {
        let root = Folder::new();
        let login = root.login(".claude-work", "work@example.com");
        let mut settings = DaemonSettings::default();
        let mut add = |provider, name: &str, directory| {
            save(&mut settings, &root.0, None, provider, name, directory)
        };
        let id = add(ProviderKind::Claude, "Work", Some(login.clone())).unwrap();
        assert!(add(ProviderKind::Claude, "work", None).is_err());
        assert!(add(ProviderKind::Claude, "Other", Some(login.clone())).is_err());
        assert!(add(ProviderKind::Claude, "Default", None).is_err());
        assert!(add(ProviderKind::Claude, "  ", None).is_err());
        assert!(add(ProviderKind::Claude, "Gone", Some(root.0.join("missing"))).is_err());
        assert!(add(ProviderKind::Kimi, "Kimi", None).is_err());
        // The same name is fine for a different harness.
        add(ProviderKind::Codex, "Work", None).unwrap();
        assert!(home(&settings, ProviderKind::Codex, Some(id)).is_err());
    }

    #[test]
    fn only_a_harness_without_any_way_to_sign_in_counts_as_signed_out() {
        let folder = Folder::new();
        let home = folder.0.join("codex");
        std::fs::create_dir_all(&home).unwrap();
        assert!(signed_out(ProviderKind::Codex, Some(&home)));
        assert!(signed_out(ProviderKind::Claude, Some(&home)));
        // Other harnesses keep their logins where Ion does not look.
        assert!(!signed_out(ProviderKind::Grok, Some(&home)));
        std::fs::write(home.join("config.toml"), "model_provider = \"own\"").unwrap();
        assert!(!signed_out(ProviderKind::Codex, Some(&home)));
        std::fs::write(home.join("settings.json"), r#"{"apiKeyHelper":"key"}"#).unwrap();
        assert!(!signed_out(ProviderKind::Claude, Some(&home)));
        std::fs::remove_file(home.join("config.toml")).unwrap();
        std::fs::write(home.join("auth.json"), "{}").unwrap();
        assert!(!signed_out(ProviderKind::Codex, Some(&home)));
    }

    #[test]
    fn existing_logins_are_suggested_until_they_are_added() {
        let user = Folder::new();
        let login = user.login(".claude-account2", "second@example.com");
        std::fs::create_dir_all(user.0.join(".claude-empty")).unwrap();
        user.login(".claudette", "unrelated@example.com");
        let mut settings = DaemonSettings::default();
        let found = suggestions(&settings, &user.0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].directory, login);
        assert_eq!(found[0].email.as_deref(), Some("second@example.com"));
        save(
            &mut settings,
            &user.0,
            None,
            ProviderKind::Claude,
            "Second",
            Some(login),
        )
        .unwrap();
        assert!(suggestions(&settings, &user.0).is_empty());
    }

    #[test]
    fn a_chosen_account_replaces_every_other_way_to_sign_in() {
        let home = PathBuf::from("/accounts/work");
        let mut command = Command::new("claude");
        command.env("ANTHROPIC_API_KEY", "other");
        apply(&mut command, ProviderKind::Claude, Some(&home));
        let environment: HashMap<_, _> = command.get_envs().collect();
        assert_eq!(
            environment[std::ffi::OsStr::new("CLAUDE_CONFIG_DIR")],
            Some(home.as_os_str())
        );
        assert_eq!(environment[std::ffi::OsStr::new("ANTHROPIC_API_KEY")], None);
        let mut command = Command::new("claude");
        apply(&mut command, ProviderKind::Claude, None);
        assert_eq!(command.get_envs().count(), 0);
    }

    #[test]
    fn a_codex_login_shows_who_it_belongs_to() {
        use base64::Engine;
        let home = Folder::new();
        assert!(!has_login(ProviderKind::Codex, &home.0));
        let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(r#"{"email":"me@example.com"}"#);
        std::fs::write(
            home.0.join("auth.json"),
            serde_json::json!({"tokens":{"id_token":format!("h.{claims}.s")}}).to_string(),
        )
        .unwrap();
        assert!(has_login(ProviderKind::Codex, &home.0));
        assert_eq!(
            email(ProviderKind::Codex, &home.0).as_deref(),
            Some("me@example.com")
        );
    }
}
