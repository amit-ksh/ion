//! Posting. Each service gets exactly the text a person approved, once.
use serde_json::{Value, json};

use super::*;

/// Why a post did not go out, and whether that is certain.
pub(super) struct Failure {
    pub sent_nothing: bool,
    pub error: anyhow::Error,
}
/// Everything before the one request that publishes.
impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self {
            sent_nothing: true,
            error,
        }
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value[key].as_str().filter(|text| !text.is_empty())
}
/// `mastodon.social` and `https://mastodon.social/` are the same server.
fn server(address: &str) -> Result<String> {
    let host = address
        .trim()
        .trim_start_matches("https://")
        .trim_end_matches('/');
    ensure!(
        host.contains('.')
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-')),
        "Write the server like mastodon.social"
    );
    Ok(host.to_ascii_lowercase())
}
fn webhook(address: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(address.trim()).ok();
    url.filter(|url| {
        url.scheme() == "https"
            && matches!(url.host_str(), Some("discord.com" | "discordapp.com"))
            && url.path().starts_with("/api/webhooks/")
    })
    .context("Paste the webhook address from Discord’s channel settings")
}

struct Bluesky {
    token: String,
    did: String,
    handle: String,
}
/// Signs in with an app password, which cannot change the account.
fn bluesky(client: &reqwest::blocking::Client, handle: &str, password: &str) -> Result<Bluesky> {
    let answer = json(
        reached(
            client
                .post("https://bsky.social/xrpc/com.atproto.server.createSession")
                .json(&json!({"identifier": handle.trim().trim_start_matches('@'), "password": password}))
                .send(),
            "Bluesky",
        )?,
        "Bluesky",
    )?;
    let part = |key: &str| {
        text(&answer, key)
            .map(str::to_owned)
            .context("Bluesky sent an answer Ion cannot read")
    };
    Ok(Bluesky {
        token: part("accessJwt")?,
        did: part("did")?,
        handle: part("handle")?,
    })
}
/// Search needs an account there since 2026.
pub(super) fn bluesky_search(
    client: &reqwest::blocking::Client,
    account: &ChannelAccount,
    password: &str,
    word: &str,
) -> Result<Value> {
    let session = bluesky(client, &account.address, password)?;
    json(
        reached(
            client
                .get("https://bsky.social/xrpc/app.bsky.feed.searchPosts")
                .query(&[
                    ("q", format!("\"{word}\"").as_str()),
                    ("sort", "latest"),
                    ("limit", "25"),
                ])
                .bearer_auth(session.token)
                .send(),
            "Bluesky",
        )?,
        "Bluesky",
    )
}

/// Try the key once and learn whose it is. Nothing is posted.
pub(super) fn check(account: &ConnectChannel) -> Result<(ChannelAccount, String)> {
    let channel = account.channel;
    ensure!(
        channel.connects(),
        "{} opens in your browser",
        channel.label()
    );
    let secret = account.secret.0.trim().to_owned();
    let address = account.address.trim().to_owned();
    ensure!(!secret.is_empty(), "Fill in both fields");
    let client = client()?;
    let (name, address) = match channel {
        Channel::Bluesky => {
            let session = bluesky(&client, &address, &secret)?;
            (format!("@{}", session.handle), session.handle)
        }
        Channel::Mastodon => {
            let server = server(&address)?;
            let answer = json(
                reached(
                    client
                        .get(format!(
                            "https://{server}/api/v1/accounts/verify_credentials"
                        ))
                        .bearer_auth(&secret)
                        .send(),
                    "Mastodon",
                )?,
                "Mastodon",
            )?;
            let name =
                text(&answer, "username").context("Mastodon did not say whose key this is")?;
            (format!("@{name}@{server}"), server)
        }
        Channel::Discord => {
            let answer = json(
                reached(client.get(webhook(&secret)?).send(), "Discord")?,
                "Discord",
            )?;
            let name = text(&answer, "name").unwrap_or("Webhook").to_owned();
            (
                if address.is_empty() { name } else { address },
                String::new(),
            )
        }
        Channel::Telegram => {
            ensure!(!address.is_empty(), "Write the channel, such as @trailhead");
            let answer = json(telegram(&client, &secret, "getMe", &json!({}))?, "Telegram")?;
            text(&answer["result"], "username").context("Telegram does not know this bot")?;
            (address.clone(), address)
        }
        Channel::DevTo => {
            let answer = json(
                reached(
                    client
                        .get("https://dev.to/api/users/me")
                        .header("api-key", &secret)
                        .send(),
                    "DEV",
                )?,
                "DEV",
            )?;
            let name = text(&answer, "username").context("DEV did not say whose key this is")?;
            (format!("@{name}"), String::new())
        }
        _ => bail!("{} opens in your browser", channel.label()),
    };
    Ok((
        ChannelAccount {
            channel,
            name,
            address,
        },
        secret,
    ))
}
fn telegram(
    client: &reqwest::blocking::Client,
    token: &str,
    method: &str,
    body: &Value,
) -> Result<reqwest::blocking::Response> {
    ensure!(
        token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-')),
        "Paste the token BotFather gave you"
    );
    reached(
        client
            .post(format!("https://api.telegram.org/bot{token}/{method}"))
            .json(body)
            .send(),
        "Telegram",
    )
}

/// Where links in a text begin and end, in bytes, as Bluesky wants them.
fn links(text: &str) -> Vec<Value> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("https://") {
        let start = from + at;
        let end = text[start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '”'))
            .map_or(text.len(), |length| start + length);
        let link = text[start..end].trim_end_matches(['.', ',', ')', '!', '?', ':', ';']);
        found.push(json!({
            "index": {"byteStart": start, "byteEnd": start + link.len()},
            "features": [{"$type": "app.bsky.richtext.facet#link", "uri": link}],
        }));
        from = end;
    }
    found
}

/// Publish one post. Returns its address when the service gives one.
pub(super) fn send(
    account: &ChannelAccount,
    secret: &str,
    post: &Post,
    image: Option<(Vec<u8>, &'static str)>,
) -> Result<Option<String>, Failure> {
    let client = client()?;
    let label = account.channel.label();
    // The request that publishes. A refusal is certain; silence is not.
    let publish = |request: reqwest::blocking::RequestBuilder| -> Result<Value, Failure> {
        let response = request.send().map_err(|error| Failure {
            sent_nothing: error.is_connect(),
            error: anyhow::anyhow!("{label} could not be reached"),
        })?;
        let refused = response.status().is_client_error();
        json(response, label).map_err(|error| Failure {
            sent_nothing: refused,
            error,
        })
    };
    match account.channel {
        Channel::Bluesky => {
            let session = bluesky(&client, &account.address, secret)?;
            let mut record = json!({
                "$type": "app.bsky.feed.post",
                "text": post.text,
                "facets": links(&post.text),
                "createdAt": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            });
            if let Some((bytes, kind)) = image {
                let blob = json(
                    reached(
                        client
                            .post("https://bsky.social/xrpc/com.atproto.repo.uploadBlob")
                            .bearer_auth(&session.token)
                            .header("content-type", kind)
                            .body(bytes)
                            .send(),
                        label,
                    )?,
                    label,
                )?;
                record["embed"] = json!({
                    "$type": "app.bsky.embed.images",
                    "images": [{"alt": post.title.clone().unwrap_or_default(), "image": blob["blob"]}],
                });
            }
            let answer = publish(
                client
                    .post("https://bsky.social/xrpc/com.atproto.repo.createRecord")
                    .bearer_auth(&session.token)
                    .json(&json!({"repo": session.did, "collection": "app.bsky.feed.post", "record": record})),
            )?;
            Ok(text(&answer, "uri")
                .and_then(|uri| uri.rsplit('/').next())
                .map(|key| format!("https://bsky.app/profile/{}/post/{key}", session.handle)))
        }
        Channel::Mastodon => {
            let api = format!("https://{}/api", account.address);
            let mut body = json!({"status": post.text});
            if let Some((bytes, kind)) = image {
                // Built by hand: the only upload Ion makes of this kind.
                let mark = Uuid::new_v4().simple().to_string();
                let mut form = format!(
                    "--{mark}\r\ncontent-disposition: form-data; name=\"file\"; filename=\"picture\"\r\ncontent-type: {kind}\r\n\r\n"
                )
                .into_bytes();
                form.extend(bytes);
                form.extend(format!("\r\n--{mark}--\r\n").into_bytes());
                let media = json(
                    reached(
                        client
                            .post(format!("{api}/v2/media"))
                            .bearer_auth(secret)
                            .header(
                                "content-type",
                                format!("multipart/form-data; boundary={mark}"),
                            )
                            .body(form)
                            .send(),
                        label,
                    )?,
                    label,
                )?;
                body["media_ids"] = json!([media["id"]]);
            }
            let answer = publish(
                client
                    .post(format!("{api}/v1/statuses"))
                    .bearer_auth(secret)
                    // The server itself refuses the same post twice.
                    .header("idempotency-key", &post.sha256)
                    .json(&body),
            )?;
            Ok(text(&answer, "url").map(str::to_owned))
        }
        Channel::Discord => {
            let mut address = webhook(secret)?;
            address.set_query(Some("wait=true"));
            publish(
                client
                    .post(address)
                    .json(&json!({"content": post.text, "allowed_mentions": {"parse": []}})),
            )?;
            Ok(None)
        }
        Channel::Telegram => {
            let url = format!("https://api.telegram.org/bot{secret}/sendMessage");
            let answer = publish(
                client
                    .post(url)
                    .json(&json!({"chat_id": account.address, "text": post.text})),
            )?;
            let id = answer["result"]["message_id"].as_i64();
            Ok(account
                .address
                .strip_prefix('@')
                .zip(id)
                .map(|(name, id)| format!("https://t.me/{name}/{id}")))
        }
        Channel::DevTo => {
            let title = post
                .title
                .clone()
                .context("An article on DEV needs a title: line in its draft")?;
            let answer = publish(
                client
                    .post("https://dev.to/api/articles")
                    .header("api-key", secret)
                    .json(&json!({"article": {"title": title, "body_markdown": post.text, "published": true}})),
            )?;
            Ok(text(&answer, "url").map(str::to_owned))
        }
        _ => Err(anyhow::anyhow!("{label} opens in your browser").into()),
    }
}

/// The page where a person posts it themselves, with everything filled in.
pub(super) fn compose_link(channel: Channel, post: &Post) -> Result<String> {
    let title = post.title.clone().unwrap_or_default();
    let link = links(&post.text)
        .first()
        .and_then(|link| link["features"][0]["uri"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let (page, fields): (&str, Vec<(&str, &str)>) = match channel {
        Channel::X => ("https://x.com/intent/post", vec![("text", &post.text)]),
        Channel::LinkedIn => (
            "https://www.linkedin.com/feed/",
            vec![("shareActive", "true"), ("text", &post.text)],
        ),
        Channel::Reddit => (
            "https://www.reddit.com/submit",
            vec![("type", "TEXT"), ("title", &title), ("text", &post.text)],
        ),
        Channel::HackerNews => (
            "https://news.ycombinator.com/submitlink",
            vec![("u", &link), ("t", &title)],
        ),
        Channel::ProductHunt => ("https://www.producthunt.com/posts/new", vec![]),
        Channel::Bluesky => (
            "https://bsky.app/intent/compose",
            vec![("text", &post.text)],
        ),
        Channel::Mastodon | Channel::Discord | Channel::Telegram | Channel::DevTo => {
            bail!("Connect {} first", channel.label())
        }
    };
    let fields: Vec<_> = fields
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .collect();
    if fields.is_empty() {
        return Ok(page.to_owned());
    }
    Ok(reqwest::Url::parse_with_params(page, fields)?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(text: &str) -> Post {
        Post {
            file: "marketing/a.md".into(),
            sha256: "a".into(),
            title: Some("Maps offline".into()),
            text: text.into(),
            to: vec![],
            when: None,
            image: None,
            sent: vec![],
        }
    }

    #[test]
    fn links_are_marked_by_bytes_without_the_full_stop_after_them() {
        let text = "Wege finden ohne Netz – größer: https://trailhead.app/ä. Mehr (https://t.co/x)";
        let marked: Vec<_> = links(text)
            .iter()
            .map(|link| {
                let part = |key: &str| link["index"][key].as_u64().unwrap() as usize;
                text[part("byteStart")..part("byteEnd")].to_owned()
            })
            .collect();
        assert_eq!(marked, ["https://trailhead.app/ä", "https://t.co/x"]);
    }

    #[test]
    fn a_person_gets_the_text_where_ion_cannot_post() {
        let link = compose_link(Channel::X, &post("Maps & more https://trailhead.app")).unwrap();
        assert_eq!(
            link,
            "https://x.com/intent/post?text=Maps+%26+more+https%3A%2F%2Ftrailhead.app"
        );
        let link = compose_link(Channel::HackerNews, &post("See https://trailhead.app")).unwrap();
        assert!(link.contains("u=https%3A%2F%2Ftrailhead.app") && link.contains("t=Maps+offline"));
        assert!(compose_link(Channel::Discord, &post("Hi")).is_err());
    }

    #[test]
    fn keys_only_ever_go_to_their_own_service() {
        assert_eq!(
            server("https://Mastodon.social/").unwrap(),
            "mastodon.social"
        );
        assert!(server("mastodon.social/path@evil.example").is_err());
        assert!(webhook("https://discord.com/api/webhooks/1/abc").is_ok());
        for address in [
            "https://discord.com.evil.example/api/webhooks/1/abc",
            "http://discord.com/api/webhooks/1/abc",
            "https://discord.com/login",
        ] {
            assert!(webhook(address).is_err(), "{address}");
        }
        assert!(telegram(&client().unwrap(), "1/../x", "getMe", &json!({})).is_err());
    }
}
