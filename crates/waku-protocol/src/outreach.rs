//! A product's life outside the project: where it is heard, what people say
//! about it, whether it is up and what it earns. Everything happens on this
//! computer, with keys the user saved; there is no service in between.
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use crate::model_servers::SecretText;

/// Drafts are Markdown files here, one per post, written by agents or people.
pub const POST_FOLDER: &str = "marketing";
pub const MAX_WORDS: usize = 8;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    Bluesky,
    Mastodon,
    Discord,
    Telegram,
    DevTo,
    X,
    LinkedIn,
    Reddit,
    HackerNews,
    ProductHunt,
}
impl Channel {
    pub const ALL: [Self; 10] = [
        Self::Bluesky,
        Self::Mastodon,
        Self::Discord,
        Self::Telegram,
        Self::DevTo,
        Self::X,
        Self::LinkedIn,
        Self::Reddit,
        Self::HackerNews,
        Self::ProductHunt,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Bluesky => "Bluesky",
            Self::Mastodon => "Mastodon",
            Self::Discord => "Discord",
            Self::Telegram => "Telegram",
            Self::DevTo => "DEV",
            Self::X => "X",
            Self::LinkedIn => "LinkedIn",
            Self::Reddit => "Reddit",
            Self::HackerNews => "Hacker News",
            Self::ProductHunt => "Product Hunt",
        }
    }
    /// The name a draft uses under `to:`. Spelling and spaces do not matter.
    pub fn named(text: &str) -> Option<Self> {
        let plain = |text: &str| -> String {
            text.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect()
        };
        let text = plain(text);
        match text.as_str() {
            "twitter" => Some(Self::X),
            "devto" => Some(Self::DevTo),
            "hn" => Some(Self::HackerNews),
            _ => Self::ALL
                .into_iter()
                .find(|channel| plain(channel.label()) == text),
        }
    }
    /// Ion posts by itself once connected. The others have no free way to post
    /// for an app, so Ion opens them with the text filled in.
    pub fn connects(self) -> bool {
        matches!(
            self,
            Self::Bluesky | Self::Mastodon | Self::Discord | Self::Telegram | Self::DevTo
        )
    }
    /// The most characters a post may have there.
    pub fn limit(self) -> Option<usize> {
        match self {
            Self::Bluesky => Some(300),
            Self::Mastodon => Some(500),
            Self::Discord => Some(2_000),
            Self::Telegram => Some(4_096),
            Self::X => Some(280),
            Self::LinkedIn => Some(3_000),
            Self::DevTo | Self::Reddit | Self::HackerNews | Self::ProductHunt => None,
        }
    }
    /// What the two fields of the connect form ask for.
    pub fn asks(self) -> (&'static str, &'static str) {
        match self {
            Self::Bluesky => ("Handle, such as name.bsky.social", "App password"),
            Self::Mastodon => ("Server, such as mastodon.social", "Access token"),
            Self::Discord => ("What to call it", "Webhook address"),
            Self::Telegram => ("Channel, such as @trailhead", "Bot token"),
            Self::DevTo => ("What to call it", "API key"),
            _ => ("", ""),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChannelAccount {
    pub channel: Channel,
    /// Who posts there, as the service itself says.
    pub name: String,
    /// The server, chat or handle needed to reach it. Never a secret.
    pub address: String,
}
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectChannel {
    pub channel: Channel,
    pub address: String,
    pub secret: SecretText,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SentPost {
    pub channel: Channel,
    pub at: u64,
    pub url: Option<String>,
}
/// One draft. `sha256` is what a person approves: a changed file is a new
/// draft and asks again.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Post {
    pub file: String,
    pub sha256: String,
    pub title: Option<String>,
    pub text: String,
    pub to: Vec<Channel>,
    /// The day or time it is meant for, as written.
    pub when: Option<String>,
    pub image: Option<String>,
    pub sent: Vec<SentPost>,
}
impl Post {
    /// Where it still has to go.
    pub fn waiting(&self) -> Vec<Channel> {
        self.to
            .iter()
            .copied()
            .filter(|channel| !self.sent.iter().any(|sent| sent.channel == *channel))
            .collect()
    }
}
/// What became of asking to publish.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Published {
    Sent {
        url: Option<String>,
    },
    /// The person finishes it in their browser.
    Open {
        url: String,
    },
}

/// Something someone said about the product in public.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Mention {
    pub id: String,
    pub source: String,
    pub author: String,
    pub text: String,
    pub url: String,
    pub at: u64,
    /// Stars, where a source has them.
    pub rating: Option<u8>,
}

/// What Ion follows for one product.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ProductSettings {
    /// The address people use, checked while Ion is open.
    pub site: Option<String>,
    /// Names to look for, such as the product and its web address.
    pub words: Vec<String>,
    /// The number in the App Store address, for its reviews.
    pub app_store: Option<String>,
    /// `owner/name` on GitHub, for its issues.
    pub github: Option<String>,
}
impl ProductSettings {
    pub fn check(&self) -> Result<(), String> {
        if let Some(site) = &self.site
            && !(site.starts_with("https://") || site.starts_with("http://"))
        {
            return Err("The address starts with https://".into());
        }
        if self.words.len() > MAX_WORDS || self.words.iter().any(|word| word.len() > 100) {
            return Err(format!("Follow at most {MAX_WORDS} short names"));
        }
        // One common word finds everything but the product.
        if self
            .words
            .iter()
            .any(|word| word.trim().chars().count() < 3)
        {
            return Err("A name to follow has at least 3 letters".into());
        }
        if let Some(id) = &self.app_store
            && (id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err("The App Store number is the digits after “id” in the address".into());
        }
        if let Some(name) = &self.github {
            let mut parts = name.split('/');
            let fine = |part: Option<&str>| {
                part.is_some_and(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                })
            };
            if !fine(parts.next()) || !fine(parts.next()) || parts.next().is_some() {
                return Err("Write the GitHub project as owner/name".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SiteStatus {
    pub up: bool,
    pub millis: u64,
    pub checked_at: u64,
    /// Since when it has been up or down without a break.
    pub since: u64,
    /// Why it counts as down.
    pub detail: Option<String>,
}
/// Money that arrived, in the smallest unit of its currency.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct Revenue {
    pub currency: String,
    /// The last 30 days, after refunds and before fees.
    pub last: i64,
    /// The 30 days before those.
    pub before: i64,
    pub payments: u32,
    pub as_of: u64,
}

/// Everything about one product outside its project.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize, TS)]
#[serde(default, rename_all = "camelCase")]
pub struct Product {
    pub settings: ProductSettings,
    pub channels: Vec<ChannelAccount>,
    pub posts: Vec<Post>,
    pub mentions: Vec<Mention>,
    /// Mentions that came in since a person last looked.
    pub fresh: u32,
    pub site: Option<SiteStatus>,
    pub revenue: Option<Revenue>,
    pub revenue_connected: bool,
    /// Sources that could not be read the last time, with the reason.
    pub problems: Vec<String>,
}

/// What can be asked for; see `Command::Outreach`.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum OutreachRequest {
    Load,
    Save {
        settings: ProductSettings,
    },
    /// Look at every source now instead of at the next round.
    Refresh,
    /// The person has read what people said.
    Seen,
    Connect {
        account: ConnectChannel,
    },
    Disconnect {
        channel: Channel,
    },
    /// A Stripe restricted key that may only read the balance; none removes it.
    ConnectRevenue {
        key: Option<SecretText>,
    },
    Publish {
        file: String,
        sha256: String,
        channel: Channel,
    },
    /// The person posted it themselves.
    MarkSent {
        file: String,
        sha256: String,
        channel: Channel,
        url: Option<String>,
    },
}
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct OutreachReply {
    pub project_id: Uuid,
    pub product: Product,
    pub published: Option<Published>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_are_found_however_people_write_them() {
        assert_eq!(Channel::named("Hacker News"), Some(Channel::HackerNews));
        assert_eq!(Channel::named("product-hunt"), Some(Channel::ProductHunt));
        assert_eq!(Channel::named("dev.to"), Some(Channel::DevTo));
        assert_eq!(Channel::named("Twitter"), Some(Channel::X));
        assert_eq!(Channel::named("fax"), None);
        for channel in Channel::ALL {
            assert_eq!(Channel::named(channel.label()), Some(channel));
            assert_eq!(channel.connects(), !channel.asks().1.is_empty());
        }
    }

    #[test]
    fn a_product_is_followed_by_names_that_can_find_it() {
        let mut settings = ProductSettings {
            site: Some("https://trailhead.app".into()),
            words: vec!["Trailhead app".into()],
            app_store: Some("389801252".into()),
            github: Some("trailhead/app".into()),
        };
        assert_eq!(settings.check(), Ok(()));
        settings.github = Some("https://github.com/trailhead/app".into());
        assert!(settings.check().unwrap_err().contains("owner/name"));
        settings.github = None;
        settings.words = vec!["go".into()];
        assert!(settings.check().unwrap_err().contains("3 letters"));
        settings.words.clear();
        settings.site = Some("trailhead.app".into());
        assert!(settings.check().unwrap_err().contains("https://"));
    }
}
