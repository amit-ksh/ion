//! What people say in public, from sources that allow reading without an
//! account or with the user's own. Only the names the user follows leave this
//! computer.
use serde_json::Value;

use super::*;

const TEXT_KEPT: usize = 2_000;
/// Reviews of the last weeks; one page holds 50.
const REVIEW_COUNTRY: &str = "us";

fn at(text: &str) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .and_then(|at| u64::try_from(at.timestamp()).ok())
}
/// Readable text from the little HTML these services send.
fn plain(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            rest = &rest[start + 1..];
            continue;
        };
        let tag = rest[start + 1..start + end].to_ascii_lowercase();
        if tag.starts_with('p') || tag.starts_with("br") || tag.starts_with("/p") {
            text.push('\n');
        }
        rest = &rest[start + end + 1..];
    }
    text.push_str(rest);
    for (code, letter) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#x27;", "'"),
        ("&#39;", "'"),
        ("&#x2F;", "/"),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ] {
        text = text.replace(code, letter);
    }
    text.trim().chars().take(TEXT_KEPT).collect()
}

fn hacker_news(answer: &Value) -> Vec<Mention> {
    let hits = answer["hits"].as_array().into_iter().flatten();
    hits.filter_map(|hit| {
        let id = hit["objectID"].as_str()?;
        let text = ["comment_text", "story_text", "title", "story_title"]
            .into_iter()
            .find_map(|key| hit[key].as_str().filter(|text| !text.is_empty()))?;
        Some(Mention {
            id: format!("hn:{id}"),
            source: "Hacker News".into(),
            author: hit["author"].as_str().unwrap_or("someone").into(),
            text: plain(text),
            url: format!("https://news.ycombinator.com/item?id={id}"),
            at: hit["created_at_i"].as_u64()?,
            rating: None,
        })
    })
    .collect()
}
fn stack_overflow(answer: &Value) -> Vec<Mention> {
    let items = answer["items"].as_array().into_iter().flatten();
    items
        .filter_map(|item| {
            Some(Mention {
                id: format!("so:{}", item["question_id"].as_u64()?),
                source: "Stack Overflow".into(),
                author: plain(item["owner"]["display_name"].as_str().unwrap_or("someone")),
                text: plain(item["title"].as_str()?),
                url: item["link"].as_str()?.into(),
                at: item["creation_date"].as_u64()?,
                rating: None,
            })
        })
        .collect()
}
fn app_store(answer: &Value, app: &str) -> Vec<Mention> {
    let label = |value: &Value| value["label"].as_str().map(str::to_owned);
    // A single review is an object, several are a list.
    let entries: Vec<&Value> = match &answer["feed"]["entry"] {
        Value::Array(entries) => entries.iter().collect(),
        Value::Null => Vec::new(),
        one => vec![one],
    };
    entries
        .into_iter()
        .filter_map(|entry| {
            let rating = label(&entry["im:rating"])?.parse().ok()?;
            let (title, text) = (label(&entry["title"])?, label(&entry["content"])?);
            Some(Mention {
                id: format!("ios:{}", label(&entry["id"])?),
                source: "App Store".into(),
                author: label(&entry["author"]["name"]).unwrap_or_else(|| "someone".into()),
                text: plain(&format!("{title}\n{text}")),
                url: format!("https://apps.apple.com/app/id{app}?action=write-review"),
                at: at(&label(&entry["updated"])?)?,
                rating: Some(rating),
            })
        })
        .collect()
}
fn github(answer: &Value, project: &str) -> Vec<Mention> {
    let issues = answer.as_array().into_iter().flatten();
    issues
        // Pull requests are work, not what users say.
        .filter(|issue| issue.get("pull_request").is_none())
        .filter_map(|issue| {
            let (title, body) = (
                issue["title"].as_str()?,
                issue["body"].as_str().unwrap_or(""),
            );
            Some(Mention {
                id: format!("gh:{project}:{}", issue["number"].as_u64()?),
                source: "GitHub".into(),
                author: issue["user"]["login"].as_str().unwrap_or("someone").into(),
                text: format!("{title}\n{body}")
                    .trim()
                    .chars()
                    .take(TEXT_KEPT)
                    .collect(),
                url: issue["html_url"].as_str()?.into(),
                at: at(issue["created_at"].as_str()?)?,
                rating: None,
            })
        })
        .collect()
}
fn bluesky(answer: &Value) -> Vec<Mention> {
    let posts = answer["posts"].as_array().into_iter().flatten();
    posts
        .filter_map(|post| {
            let uri = post["uri"].as_str()?;
            let handle = post["author"]["handle"].as_str()?;
            let key = uri.rsplit('/').next()?;
            Some(Mention {
                id: format!("bsky:{uri}"),
                source: "Bluesky".into(),
                author: format!("@{handle}"),
                text: post["record"]["text"]
                    .as_str()?
                    .chars()
                    .take(TEXT_KEPT)
                    .collect(),
                url: format!("https://bsky.app/profile/{handle}/post/{key}"),
                at: at(post["record"]["createdAt"].as_str()?)
                    .or_else(|| at(post["indexedAt"].as_str()?))?,
                rating: None,
            })
        })
        .collect()
}

/// GitHub answers more often to someone who is signed in, and many already are
/// through its own program. Ion never sees that sign-in.
fn github_issues(client: &reqwest::blocking::Client, project: &str) -> Result<Value> {
    let path = format!("repos/{project}/issues?state=all&sort=created&per_page=50");
    if crate::command_env::find_executable("gh").is_some() {
        let output = crate::command_env::plain_command("gh")
            .args(["api", &path])
            .stdin(std::process::Stdio::null())
            .output();
        if let Ok(output) = output
            && output.status.success()
            && let Ok(answer) = serde_json::from_slice(&output.stdout)
        {
            return Ok(answer);
        }
    }
    json(
        reached(
            client.get(format!("https://api.github.com/{path}")).send(),
            "GitHub",
        )?,
        "GitHub",
    )
}

/// Ask every source. One that fails does not keep the others back.
pub(super) fn everywhere(
    settings: &ProductSettings,
    account: Option<&(ChannelAccount, String)>,
) -> (Vec<Mention>, Vec<String>) {
    let (mut mentions, mut problems) = (Vec::new(), Vec::new());
    let client = match client() {
        Ok(client) => client,
        Err(error) => return (mentions, vec![format!("{error:#}")]),
    };
    let mut take = |found: Result<Vec<Mention>>| match found {
        Ok(found) => mentions.extend(found),
        Err(error) => {
            let problem = format!("{error:#}");
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        }
    };
    let ask = |url: &str, fields: &[(&str, &str)], who: &str| {
        json(reached(client.get(url).query(fields).send(), who)?, who)
    };
    for word in &settings.words {
        let quoted = format!("\"{}\"", word.trim());
        take(
            ask(
                "https://hn.algolia.com/api/v1/search_by_date",
                &[
                    ("query", &quoted),
                    ("tags", "(story,comment)"),
                    ("hitsPerPage", "30"),
                ],
                "Hacker News",
            )
            .map(|answer| hacker_news(&answer)),
        );
        take(
            ask(
                "https://api.stackexchange.com/2.3/search",
                &[
                    ("order", "desc"),
                    ("sort", "creation"),
                    ("intitle", word.trim()),
                    ("site", "stackoverflow"),
                    ("pagesize", "20"),
                ],
                "Stack Overflow",
            )
            .map(|answer| stack_overflow(&answer)),
        );
        if let Some((account, password)) = account {
            take(
                channels::bluesky_search(&client, account, password, word.trim())
                    .map(|answer| bluesky(&answer)),
            );
        }
    }
    if let Some(app) = &settings.app_store {
        let url = format!(
            "https://itunes.apple.com/{REVIEW_COUNTRY}/rss/customerreviews/page=1/id={app}/sortby=mostrecent/json"
        );
        take(ask(&url, &[], "The App Store").map(|answer| app_store(&answer, app)));
    }
    if let Some(project) = &settings.github {
        take(github_issues(&client, project).map(|answer| github(&answer, project)));
    }
    (mentions, problems)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_source_becomes_the_same_kind_of_note() {
        let hn = hacker_news(&json!({"hits":[
            {"objectID":"1","author":"ann","created_at_i":10,"comment_text":"It&#x27;s <i>good</i><p>Really &amp; truly"},
            {"objectID":"2","author":"bob","created_at_i":11}]}));
        assert_eq!(hn.len(), 1);
        assert_eq!(hn[0].text, "It's good\nReally & truly");
        assert_eq!(hn[0].url, "https://news.ycombinator.com/item?id=1");

        let review = json!({"id":{"label":"9"},"title":{"label":"Lost"},"content":{"label":"No maps"},
            "im:rating":{"label":"2"},"author":{"name":{"label":"cy"}},"updated":{"label":"2026-12-25T04:46:04-07:00"}});
        for entry in [review.clone(), json!([review])] {
            let reviews = app_store(&json!({"feed":{"entry":entry}}), "42");
            assert_eq!(
                (reviews[0].rating, reviews[0].text.as_str()),
                (Some(2), "Lost\nNo maps")
            );
        }
        assert!(app_store(&json!({"feed":{}}), "42").is_empty());

        let issues = github(
            &json!([{"number":3,"title":"Crash","body":null,"html_url":"https://github.com/a/b/issues/3",
                     "user":{"login":"dee"},"created_at":"2026-12-01T00:00:00Z"},
                    {"number":4,"title":"Fix","pull_request":{},"html_url":"x","created_at":"2026-12-01T00:00:00Z"}]),
            "a/b",
        );
        assert_eq!(issues.len(), 1);
        assert_eq!(
            (issues[0].id.as_str(), issues[0].text.as_str()),
            ("gh:a/b:3", "Crash")
        );

        let posts = bluesky(
            &json!({"posts":[{"uri":"at://did:plc:x/app.bsky.feed.post/3k","author":{"handle":"eve.example"},
            "record":{"text":"Nice","createdAt":"2026-12-01T00:00:00.000Z"}}]}),
        );
        assert_eq!(posts[0].url, "https://bsky.app/profile/eve.example/post/3k");
        assert!(stack_overflow(&json!({"error_id":502})).is_empty());
    }

    #[test]
    #[ignore = "Asks public services on the internet"]
    fn public_sources_still_answer_in_the_expected_form() {
        let settings = ProductSettings {
            words: vec!["zed editor".into()],
            app_store: Some("389801252".into()),
            ..Default::default()
        };
        let (mentions, problems) = everywhere(&settings, None);
        assert_eq!(problems, Vec::<String>::new());
        for source in ["Hacker News", "App Store", "Stack Overflow"] {
            assert!(
                mentions.iter().any(|mention| mention.source == source),
                "{source}"
            );
        }
    }
}
