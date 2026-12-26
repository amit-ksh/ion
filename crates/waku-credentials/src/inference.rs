//! Inference credentials stay inside this module; callers only get requests
//! that already carry them.
use crate::{CredentialKind, CredentialService, TOKEN_FACTORY_BASE_URL};
use anyhow::{Result, ensure};
#[derive(Clone)]
pub struct Inference {
    source: Source,
}
#[derive(Clone)]
enum Source {
    Personal(String),
    Server {
        base_url: String,
        key: Option<String>,
    },
}
impl Inference {
    pub fn personal(key: String) -> Result<Self> {
        check_key(&key)?;
        Ok(Self {
            source: Source::Personal(key),
        })
    }
    /// Any OpenAI-compatible server. One on this computer usually has no key.
    pub fn server(base_url: String, key: Option<String>) -> Result<Self> {
        if let Some(key) = &key {
            check_key(key)?;
        }
        Ok(Self {
            source: Source::Server { base_url, key },
        })
    }
    pub fn runtime() -> Result<Self> {
        #[cfg(target_os = "linux")]
        if let Some(path) = std::env::var_os("WAKU_NEBIUS_KEY_FILE") {
            return Self::personal(crate::read_private_nebius_key_file(std::path::Path::new(
                &path,
            ))?);
        }
        if let Some(key) = crate::vault::get(CredentialKind::NebiusTokenFactoryApiKey.account())? {
            return Self::personal(key);
        }
        anyhow::bail!("Save your own Nebius key first")
    }
    pub(crate) fn catalog(service: &CredentialService) -> Result<Self> {
        if let Some(key) = service
            .volatile
            .lock()
            .unwrap()
            .get(&CredentialKind::NebiusTokenFactoryApiKey)
            .cloned()
        {
            return Self::personal(key);
        }
        Self::runtime()
    }
    pub fn request(
        &self,
        client: &reqwest::blocking::Client,
        path: &str,
    ) -> Result<reqwest::blocking::RequestBuilder> {
        ensure!(
            ["models", "chat/completions"].contains(&path),
            "Unsupported inference operation"
        );
        let method = if path == "models" {
            reqwest::Method::GET
        } else {
            reqwest::Method::POST
        };
        match &self.source {
            Source::Personal(key) => Ok(client
                .request(method, format!("{TOKEN_FACTORY_BASE_URL}/{path}"))
                .bearer_auth(key)),
            Source::Server { base_url, key } => {
                let request = client.request(method, format!("{base_url}/{path}"));
                Ok(match key {
                    Some(key) => request.bearer_auth(key),
                    None => request,
                })
            }
        }
    }
}
fn check_key(key: &str) -> Result<()> {
    ensure!(
        !key.is_empty() && key.len() <= 16384 && !key.contains(['\r', '\n']),
        "Invalid inference credential"
    );
    Ok(())
}
