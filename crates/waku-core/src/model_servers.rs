//! Which server answers for a model. Ion's own agent talks to Nebius Token
//! Factory under plain model names, and to every saved server under
//! `server/<id>/<model>`, so a renamed server keeps its tasks.
use std::net::IpAddr;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use parking_lot::Mutex;
use serde_json::Value;
use uuid::Uuid;
use waku_credentials::inference::Inference;
use waku_protocol::model::ProviderModel;
use waku_protocol::model_servers::{ModelServer, ModelServerStatus, SecretText};
use waku_protocol::settings::DaemonSettings;

const MAX_SERVERS: usize = 16;
const MAX_MODELS: usize = 200;
const PREFIX: &str = "server/";
/// Assumed when neither the server nor the user says how much a model holds.
const DEFAULT_CONTEXT: u64 = 32_768;
const LIST_TIMEOUT: Duration = Duration::from_secs(8);

/// Saved servers, for the parts of the daemon that start far from its settings.
static SERVERS: Mutex<Vec<ModelServer>> = Mutex::new(Vec::new());
pub(crate) fn publish(settings: &DaemonSettings) {
    SERVERS.lock().clone_from(&settings.model_servers);
}
pub(crate) fn any() -> bool {
    !SERVERS.lock().is_empty()
}

fn vault_account(id: Uuid) -> String {
    format!("model-server-{}", id.simple())
}
pub(crate) fn model_id(server: Uuid, model: &str) -> String {
    format!("{PREFIX}{server}/{model}")
}
fn split(model: &str) -> Option<(Uuid, &str)> {
    let (id, model) = model.strip_prefix(PREFIX)?.split_once('/')?;
    Some((Uuid::parse_str(id).ok()?, model))
}

/// The connection a model runs on, and the name its server knows it by.
pub(crate) struct Connection {
    pub inference: Inference,
    /// `None` when the task has not chosen one yet.
    pub model: Option<String>,
    pub server: Option<ModelServer>,
}
pub(crate) fn connect(model: Option<&str>) -> Result<Connection> {
    if let Some((id, name)) = model.and_then(split) {
        let server = SERVERS
            .lock()
            .iter()
            .find(|server| server.id == id)
            .cloned()
            .context("This model's server was removed. Add it again in Settings, or choose another model")?;
        return open(server, Some(name.to_owned()));
    }
    // Without a choice, a server the user added comes before a paid service.
    if model.is_none()
        && let Some(server) = SERVERS.lock().first().cloned()
        && let Some(first) = list(&server)?.into_iter().next()
    {
        return open(server, Some(first.id));
    }
    Ok(Connection {
        inference: Inference::runtime()?,
        model: model.map(str::to_owned),
        server: None,
    })
}
fn open(server: ModelServer, model: Option<String>) -> Result<Connection> {
    Ok(Connection {
        inference: transport(&server)?,
        model,
        server: Some(server),
    })
}
fn transport(server: &ModelServer) -> Result<Inference> {
    // A server without a key never needs a vault, which some computers lack.
    let key = if server.has_key {
        waku_credentials::model_key::get(&vault_account(server.id))
            .ok()
            .flatten()
            .with_context(|| {
                format!(
                    "The key for {} could not be read. Save it again",
                    server.name
                )
            })?
            .into()
    } else {
        None
    };
    Inference::server(server.base_url.clone(), key)
}

/// One model as its server describes it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Listed {
    pub id: String,
    pub context_tokens: u64,
}
fn read_catalog(server: &ModelServer, catalog: &Value) -> Vec<Listed> {
    let fallback = server.context_tokens.unwrap_or(DEFAULT_CONTEXT);
    let mut found: Vec<Listed> = catalog["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let id = entry["id"].as_str().filter(|id| !id.is_empty())?;
            // Servers disagree on the name; the user's own number wins.
            let reported = ["context_length", "max_model_len", "context_window"]
                .iter()
                .find_map(|field| entry[field].as_u64())
                .filter(|tokens| (1_024..=32_000_000).contains(tokens));
            Some(Listed {
                id: id.to_owned(),
                context_tokens: server.context_tokens.or(reported).unwrap_or(fallback),
            })
        })
        .filter(|model| waku_credentials::is_chat_model(&model.id))
        .collect();
    for id in &server.models {
        if !found.iter().any(|model| model.id == *id) {
            found.push(Listed {
                id: id.clone(),
                context_tokens: fallback,
            });
        }
    }
    found.truncate(MAX_MODELS);
    found
}
/// What a server offers. A list typed by the user stands in for a server that
/// has none, but never hides that it cannot be reached.
pub(crate) fn list(server: &ModelServer) -> Result<Vec<Listed>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(LIST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let response = transport(server)?
        .request(&client, "models")?
        .send()
        .with_context(|| {
            format!(
                "Could not reach {} at {}. Check that it is running",
                server.name, server.base_url
            )
        })?;
    let status = response.status();
    let catalog: Value = if status.is_success() {
        use std::io::Read as _;
        serde_json::from_reader(response.take(4 * 1024 * 1024)).unwrap_or_default()
    } else if matches!(status.as_u16(), 401 | 403) {
        bail!("{} refused the key (HTTP {status})", server.name);
    } else {
        Value::Null
    };
    let models = read_catalog(server, &catalog);
    ensure!(
        !models.is_empty(),
        "{} did not list any models. Load one there, or type its name here",
        server.name
    );
    Ok(models)
}
/// The model as pickers show it, under the name of its server.
pub(crate) fn provider_models() -> Vec<ProviderModel> {
    let servers = SERVERS.lock().clone();
    servers
        .iter()
        .flat_map(|server| {
            list(server).unwrap_or_default().into_iter().map(|model| {
                ProviderModel::new(model_id(server.id, &model.id), &model.id)
                    .sub_provider(server.name.clone())
            })
        })
        .collect()
}

/// Plain HTTP stays on this computer or network, and never carries a key off
/// this computer.
fn check_url(text: &str, has_key: bool) -> Result<String> {
    let url = url::Url::parse(text.trim())
        .ok()
        .filter(|url| url.has_host() && url.username().is_empty() && url.password().is_none())
        .filter(|url| url.query().is_none() && url.fragment().is_none())
        .context("Enter the server's address, such as http://localhost:11434/v1")?;
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    let address = host.parse::<IpAddr>().ok();
    let this_computer =
        host.eq_ignore_ascii_case("localhost") || address.is_some_and(|ip| ip.is_loopback());
    let this_network = host.ends_with(".local")
        || !host.contains(['.', ':'])
        || address.is_some_and(|ip| match ip {
            IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(),
            IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local(),
        });
    match url.scheme() {
        "https" => {}
        "http" if this_computer => {}
        "http" if this_network && !has_key => {}
        "http" if this_network => {
            bail!("A key needs an https address, unless the server is on this computer")
        }
        _ => bail!("Use an https address for a server on the internet"),
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// Add a server or change one. `None` for the key keeps the saved one, and an
/// empty key removes it.
pub(crate) fn save(
    settings: &mut DaemonSettings,
    mut server: ModelServer,
    key: Option<SecretText>,
) -> Result<()> {
    ensure!(!server.id.is_nil(), "Choose an ID for this server");
    server.name = server.name.trim().to_owned();
    ensure!(
        !server.name.is_empty()
            && server.name.chars().count() <= 60
            && !server.name.chars().any(char::is_control),
        "Give the server a name of at most 60 characters"
    );
    server.models = server
        .models
        .iter()
        .map(|model| model.trim().to_owned())
        .filter(|model| !model.is_empty())
        .collect();
    server.models.dedup();
    ensure!(
        server.models.len() <= MAX_MODELS
            && server
                .models
                .iter()
                .all(|model| model.len() <= 256 && !model.chars().any(char::is_control)),
        "Write each model name exactly as the server knows it"
    );
    ensure!(
        server
            .context_tokens
            .is_none_or(|tokens| (1_024..=32_000_000).contains(&tokens)),
        "The context size is a number of tokens, at least 1024"
    );
    let account = vault_account(server.id);
    let key = key.map(|key| key.0.trim().to_owned());
    let had_key = settings
        .model_servers
        .iter()
        .any(|saved| saved.id == server.id && saved.has_key);
    server.has_key = key.as_ref().map_or(had_key, |key| !key.is_empty());
    server.base_url = check_url(&server.base_url, server.has_key)?;
    let others = settings
        .model_servers
        .iter()
        .filter(|saved| saved.id != server.id);
    ensure!(
        !others
            .clone()
            .any(|saved| saved.name.eq_ignore_ascii_case(&server.name)),
        "Another server already uses this name"
    );
    ensure!(
        others.count() < MAX_SERVERS,
        "Remove a server before adding another"
    );
    match key {
        Some(key) if key.is_empty() => {
            if had_key {
                waku_credentials::model_key::delete(&account)?;
            }
        }
        Some(key) => {
            // Checks the key's shape before anything is stored.
            Inference::server(server.base_url.clone(), Some(key.clone()))?;
            waku_credentials::model_key::set(&account, &key)
                .context("The key could not be saved in this computer's vault")?;
        }
        None => {}
    }
    match settings
        .model_servers
        .iter_mut()
        .find(|saved| saved.id == server.id)
    {
        Some(saved) => *saved = server,
        None => settings.model_servers.push(server),
    }
    Ok(())
}
pub(crate) fn remove(settings: &mut DaemonSettings, id: Uuid) -> Result<()> {
    let index = settings
        .model_servers
        .iter()
        .position(|server| server.id == id)
        .context("This server was already removed")?;
    if settings.model_servers[index].has_key {
        waku_credentials::model_key::delete(&vault_account(id))
            .context("The server's key could not be removed from the vault")?;
    }
    settings.model_servers.remove(index);
    Ok(())
}
/// Every saved server with what it answers right now, asked side by side.
pub(crate) fn statuses(settings: &DaemonSettings) -> Vec<ModelServerStatus> {
    std::thread::scope(|scope| {
        let asked: Vec<_> = settings
            .model_servers
            .iter()
            .map(|server| (server, scope.spawn(|| list(server))))
            .collect();
        asked
            .into_iter()
            .map(|(server, answer)| {
                let answer = answer
                    .join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Could not check this server")));
                let (models, error) = match answer {
                    Ok(models) => (models.into_iter().map(|model| model.id).collect(), None),
                    Err(error) => (Vec::new(), Some(error.to_string())),
                };
                ModelServerStatus {
                    server: server.clone(),
                    models,
                    error,
                }
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::team_test_http::Server;

    fn server(base_url: &str) -> ModelServer {
        ModelServer {
            id: Uuid::new_v4(),
            name: "Local".into(),
            base_url: base_url.into(),
            models: vec![],
            context_tokens: None,
            has_key: false,
        }
    }

    #[test]
    fn a_model_name_keeps_its_server_and_its_own_slashes() {
        let id = Uuid::new_v4();
        let saved = model_id(id, "qwen/qwen3-coder:30b");
        assert_eq!(split(&saved), Some((id, "qwen/qwen3-coder:30b")));
        assert_eq!(split("nvidia/nemotron-3-super-120b-a12b"), None);
        assert_eq!(split("server/not-an-id/model"), None);
    }

    #[test]
    fn plain_http_stays_close_and_never_carries_a_key_away() {
        for local in [
            "http://localhost:11434/v1/",
            "http://127.0.0.1:1234/v1",
            "http://[::1]:8080/v1",
        ] {
            assert!(check_url(local, true).is_ok(), "{local}");
        }
        assert_eq!(
            check_url("http://localhost:11434/v1/", false).unwrap(),
            "http://localhost:11434/v1"
        );
        for near in [
            "http://192.168.1.20:11434/v1",
            "http://studio.local/v1",
            "http://nas:80/v1",
        ] {
            assert!(check_url(near, false).is_ok(), "{near}");
            assert!(check_url(near, true).is_err(), "{near}");
        }
        assert!(check_url("https://models.example.com/v1", true).is_ok());
        for bad in [
            "http://models.example.com/v1",
            "http://8.8.8.8/v1",
            "ftp://localhost/v1",
            "https://user:pass@example.com/v1",
            "https://example.com/v1?key=1",
            "localhost:11434",
            "",
        ] {
            assert!(check_url(bad, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_server_needs_no_key_and_lists_only_models_that_can_chat() {
        let body = serde_json::json!({"object":"list","data":[
            {"id":"qwen3-coder","max_model_len":131_072},{"id":"nomic-embed-text"},{"id":"small"}]});
        let http = Server::new(vec![(200, body.to_string().into_bytes())]);
        let mut saved = server(&format!("{}/v1", http.url));
        saved.models = vec!["typed-by-hand".into(), "small".into()];
        let models = list(&saved).unwrap();
        let names: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(names, ["qwen3-coder", "small", "typed-by-hand"]);
        assert_eq!(models[0].context_tokens, 131_072);
        assert_eq!(models[1].context_tokens, DEFAULT_CONTEXT);
        let request = &http.finish()[0];
        assert!(request.line.starts_with("GET /v1/models "));
        assert!(
            !request
                .headers
                .to_ascii_lowercase()
                .contains("authorization")
        );
    }

    #[test]
    fn a_silent_or_refusing_server_says_what_to_do() {
        let http = Server::new(vec![(401, b"{}".to_vec())]);
        let error = list(&server(&http.url)).unwrap_err().to_string();
        assert!(error.contains("refused the key"), "{error}");
        http.finish();
        // A server without a list still works with names typed by the user.
        let http = Server::new(vec![(404, b"{}".to_vec())]);
        let mut typed = server(&http.url);
        typed.models = vec!["mine".into()];
        assert_eq!(list(&typed).unwrap()[0].id, "mine");
        http.finish();
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = closed.local_addr().unwrap();
        drop(closed);
        let error = list(&server(&format!("http://{address}/v1"))).unwrap_err();
        assert!(error.to_string().contains("Check that it is running"));
    }

    #[test]
    fn servers_are_added_changed_and_removed_with_clear_rules() {
        let mut settings = DaemonSettings::default();
        let mut first = server("http://localhost:11434/v1");
        first.name = " Ollama ".into();
        save(
            &mut settings,
            first.clone(),
            Some(SecretText(String::new())),
        )
        .unwrap();
        assert_eq!(settings.model_servers[0].name, "Ollama");
        let mut twin = server("http://localhost:1234/v1");
        twin.name = "ollama".into();
        assert!(save(&mut settings, twin, Some(SecretText(String::new()))).is_err());
        first.name = "Studio".into();
        first.context_tokens = Some(10);
        assert!(
            save(
                &mut settings,
                first.clone(),
                Some(SecretText(String::new()))
            )
            .is_err()
        );
        first.context_tokens = Some(65_536);
        save(
            &mut settings,
            first.clone(),
            Some(SecretText(String::new())),
        )
        .unwrap();
        assert_eq!(settings.model_servers, [first.clone()]);
        remove(&mut settings, first.id).unwrap();
        assert!(remove(&mut settings, first.id).is_err());
    }
}
