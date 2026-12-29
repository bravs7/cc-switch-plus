//! The public lists. The requests carry nothing about the user.
//!
//! - tokenusage.dev names a Codex announcement within a minute. Its wording comes from the
//!   service X offers for embedding a public post.
//! - tibosay.com also reads replies on X and knows a reset that is planned for a day.
//! - claude-resets.com (CC BY 4.0) covers Claude, Codex and Antigravity, with the wording.
//!   It also has times with more usage than usual.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::Value;
use tauri::AppHandle;

use super::{wording, Post, Source, What};
use crate::plus::readings::Service;
use crate::plus::{accounts, now, unix, with, DAY};

/// Older posts are of no use, except for the latest reset of a service.
const KEPT: i64 = 7 * DAY;
const FIRST: Duration = Duration::from_secs(8);
const EVERY: Duration = Duration::from_secs(15 * 60);
/// When a list has not answered, for example because the network is not up yet.
const RETRY: Duration = Duration::from_secs(2 * 60);
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BYTES: usize = 1024 * 1024;
/// Posts whose wording is asked for in one go.
const WORDINGS: usize = 5;

#[derive(Deserialize)]
struct Catalog {
    providers: HashMap<String, Provider>,
}
#[derive(Deserialize)]
struct Provider {
    events: Vec<Value>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    id: String,
    date: String,
    kind: String,
    reset_type: Option<String>,
    usable_until: Option<String>,
    note: Option<String>,
}

#[derive(Deserialize)]
struct Alerts {
    resets: Vec<Value>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Alert {
    post_id: String,
    posted_at: String,
    reset_type: Option<String>,
}

#[derive(Deserialize)]
struct Status {
    data: Plans,
}
#[derive(Deserialize)]
struct Plans {
    scheduled_reset: Option<Plan>,
}
#[derive(Deserialize)]
struct Plan {
    id: String,
    announced_at: String,
    scheduled_for: Option<String>,
    reset_type: Option<String>,
    text: String,
}

#[derive(Deserialize)]
struct Embed {
    html: String,
}

/// The entries that can be read. One odd entry does not cost the others.
fn entries<T: DeserializeOwned>(all: Vec<Value>) -> impl Iterator<Item = T> {
    all.into_iter()
        .filter_map(|entry| serde_json::from_value(entry).ok())
}

/// A reset, unless a list calls it a banked one.
fn reset(kind: Option<&str>) -> What {
    match kind {
        Some("banked") => What::Saved,
        _ => What::Reset,
    }
}

impl Post {
    fn new(service: Service, source: Source, id: &str, at: &str, what: What) -> Option<Self> {
        Some(Self {
            service,
            id: id.parse().ok()?,
            at: unix(at)?,
            what,
            until: None,
            by: None,
            arrived: None,
            text: String::new(),
            source,
        })
    }
}

impl Catalog {
    fn posts(self) -> Vec<Post> {
        let mut posts = Vec::new();
        for (name, provider) in self.providers {
            let service = match name.as_str() {
                "claude" => Service::Claude,
                "codex" => Service::Codex,
                "gemini" => Service::Agy,
                _ => continue,
            };
            posts.extend(entries(provider.events).filter_map(|e| Self::post(service, e)));
        }
        posts
    }

    fn post(service: Service, event: Event) -> Option<Post> {
        let text = event.note.unwrap_or_default();
        let (what, until) = match event.kind.as_str() {
            "reset" => {
                let until = event.usable_until.as_deref().and_then(unix);
                (reset(event.reset_type.as_deref()), until)
            }
            "policy" => {
                let (amount, end) = wording::more(&text, unix(&event.date)?)?;
                (What::More(amount), Some(end))
            }
            _ => return None,
        };
        let post = Post::new(service, Source::ClaudeResets, &event.id, &event.date, what)?;
        Some(Post {
            until,
            text,
            ..post
        })
    }
}

impl Alerts {
    fn posts(self) -> Vec<Post> {
        let post = |a: Alert| {
            let what = reset(a.reset_type.as_deref());
            Post::new(
                Service::Codex,
                Source::TokenUsage,
                &a.post_id,
                &a.posted_at,
                what,
            )
        };
        entries(self.resets).filter_map(post).collect()
    }
}

impl Plan {
    fn post(self) -> Option<Post> {
        let what = reset(self.reset_type.as_deref());
        let post = Post::new(
            Service::Codex,
            Source::TiboSay,
            &self.id,
            &self.announced_at,
            what,
        )?;
        let by = self.scheduled_for.as_deref().and_then(unix);
        // A reply starts with the names of the people it answers.
        let words = self.text.split_whitespace();
        let text: Vec<_> = words.skip_while(|word| word.starts_with('@')).collect();
        Some(Post {
            by: by.filter(|by| *by > post.at),
            text: text.join(" "),
            ..post
        })
    }
}

impl Embed {
    /// The wording of a post, without markup and shortened links.
    fn wording(&self) -> Option<String> {
        static BODY: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?s)<p[^>]*>(.*?)</p>").unwrap());
        static MARKUP: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"<[^>]*>|https://t\.co/\w+|pic\.twitter\.com/\w+").unwrap()
        });
        let text = MARKUP.replace_all(BODY.captures(&self.html)?.get(1)?.as_str(), " ");
        let text = [
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&#39;", "'"),
            ("&amp;", "&"),
        ]
        .iter()
        .fold(text.into_owned(), |text, (from, to)| text.replace(from, to));
        Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

/// New posts first, known ones after them. The first one with a wording counts.
fn merge(new: Vec<Post>, known: Vec<Post>, now: i64) -> Vec<Post> {
    let more = |p: &Post| matches!(p.what, What::More(_));
    let mut all: Vec<Post> = Vec::new();
    for post in new.into_iter().chain(known) {
        match all
            .iter_mut()
            .find(|p| p.id == post.id && more(p) == more(&post))
        {
            Some(same) => {
                let (by, arrived) = (same.by.or(post.by), same.arrived.or(post.arrived));
                // A list may only find out later that it is a banked one.
                let saved = same.what == What::Saved || post.what == What::Saved;
                if same.text.is_empty() {
                    *same = post;
                }
                (same.by, same.arrived) = (by, arrived);
                if saved {
                    same.what = What::Saved;
                }
            }
            None => all.push(post),
        }
    }
    let mut latest: HashMap<(Service, bool), i64> = HashMap::new();
    for post in all.iter().filter(|p| !more(p)) {
        let at = latest
            .entry((post.service, post.what == What::Saved))
            .or_default();
        *at = post.at.max(*at);
    }
    all.retain(|p| match p.what {
        What::More(_) => p.until.is_some_and(|until| now < until),
        _ => now - p.at < KEPT || latest[&(p.service, p.what == What::Saved)] == p.at,
    });
    all
}

async fn get<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    let request = crate::proxy::http_client::https_only()?.get(url);
    let mut answer = request
        .timeout(TIMEOUT)
        .send()
        .await
        .and_then(|answer| answer.error_for_status())
        .map_err(|error| error.without_url().to_string())?;
    let mut body = Vec::new();
    while let Some(part) = answer
        .chunk()
        .await
        .map_err(|e| e.without_url().to_string())?
    {
        body.extend_from_slice(&part);
        if body.len() > MAX_BYTES {
            return Err("answer too large".into());
        }
    }
    serde_json::from_slice(&body).map_err(|error| error.to_string())
}

/// The answer of one list. None, with a note in the log, when there was none.
async fn ask<T: DeserializeOwned>(name: &str, url: &str) -> Option<T> {
    let answer = get(url).await;
    answer
        .inspect_err(|error| log::info!("[Plus] {name}: {error}"))
        .ok()
}

/// Asks all lists. Returns whether every one of them answered.
async fn read(app: &AppHandle) -> bool {
    // The same switch that keeps limits from being asked for in the background.
    if crate::settings::get_settings().official_quota_manual_only {
        return true;
    }
    let accounts = accounts::list(app).await;
    if accounts.is_empty() {
        return true;
    }
    let codex = accounts.iter().any(|a| a.service == Service::Codex);
    let for_codex = async {
        if !codex {
            return (None, None);
        }
        tokio::join!(
            ask::<Alerts>("tokenusage.dev", "https://tokenusage.dev/api/resets"),
            ask::<Status>("tibosay.com", "https://tibosay.com/api/codex/v1/status"),
        )
    };
    let catalog = ask::<Catalog>("claude-resets.com", "https://claude-resets.com/api/resets");
    let (catalog, (alerts, status)) = tokio::join!(catalog, for_codex);

    let now = now();
    let for_all = catalog.is_some();
    let for_codex = for_all && alerts.is_some() && status.is_some();
    let mut new = alerts.map(Alerts::posts).unwrap_or_default();
    let planned = status.is_some();
    new.extend(status.and_then(|s| s.data.scheduled_reset?.post()));
    new.extend(catalog.map(Catalog::posts).unwrap_or_default());
    let mut unknown: Vec<u64> = with(|plus| {
        let mut known = std::mem::take(&mut plus.saved.posts);
        // A plan the list has taken back or replaced no longer counts.
        known.retain(|p| {
            let ahead = p.source == Source::TiboSay && p.due().is_some_and(|due| due > now);
            !(planned && ahead && p.arrived.is_none())
        });
        plus.saved.posts = merge(new, known, now);
        for service in Service::ALL {
            let answered = if service == Service::Codex {
                for_codex
            } else {
                for_all
            };
            if answered {
                plus.checked.insert(service, now);
            }
        }
        plus.save();
        let posts = plus.saved.posts.iter();
        posts.filter(|p| !p.known()).map(|p| p.id).collect()
    });

    // The newest first.
    unknown.sort_unstable_by(|a, b| b.cmp(a));
    for id in unknown.into_iter().take(WORDINGS) {
        let url = format!(
            "https://publish.x.com/oembed?url=https%3A%2F%2Fx.com%2Fi%2Fstatus%2F{id}&omit_script=1&dnt=1"
        );
        let Some(embed) = ask::<Embed>("post on X", &url).await else {
            continue;
        };
        with(|plus| {
            for post in plus.saved.posts.iter_mut().filter(|p| p.id == id) {
                post.text = embed.wording().unwrap_or_default();
            }
            plus.save();
        });
    }
    for_all && (!codex || for_codex)
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST).await;
        loop {
            let pause = if read(&app).await { EVERY } else { RETRY };
            tokio::time::sleep(pause).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::tests::{at, post};
    use super::super::{landed, news, State};
    use super::*;
    use crate::plus::HOUR;

    #[test]
    fn reads_the_lists_and_keeps_what_is_known() {
        let now = at("2026-12-29T00:40");
        let catalog: Catalog = serde_json::from_value(serde_json::json!({"meta": {}, "providers": {
            "claude": {"name": "Claude", "events": [
                {"id": "7", "date": "2026-12-28T10:00:00Z", "kind": "policy"},
                {"id": "8", "date": "2026-12-28T10:00:00Z", "kind": "reset", "resetType": "banked",
                 "usableUntil": "2026-12-30T07:59:00Z", "note": "One each."},
                {"id": "page", "date": "2026-12-28T10:00:00Z", "kind": "reset"},
                {"id": 11, "note": "Not as expected."},
                {"id": "9", "date": "2026-09-01T10:00:00Z", "kind": "other"}]},
            "codex": {"events": [
                {"id": "5", "date": "2026-12-28T00:04:56Z", "kind": "reset", "note": "Done."}]},
            "grok": {"events": [{"id": "4", "date": "2026-12-28T10:00:00Z", "kind": "reset"}]},
        }}))
        .unwrap();
        let alerts: Alerts = serde_json::from_value(serde_json::json!({"resets": [
            {"postId": "5", "postedAt": "2026-12-28T00:04:56.000Z", "resetType": "automatic"},
            {"postId": "6", "postedAt": "2026-12-28T23:03:48.000Z", "resetType": null},
        ]}))
        .unwrap();
        let mut new = alerts.posts();
        new.extend(catalog.posts());
        let mut known = post(6, now - HOUR, "known");
        known.arrived = Some(now - 9);
        let mut all = merge(new, vec![known], now);
        all.sort_by_key(|p| p.id);
        let short: Vec<_> = all
            .iter()
            .map(|p| (p.id, p.text.as_str(), p.what == What::Saved))
            .collect();
        assert_eq!(
            short,
            [
                (5, "Done.", false),
                (6, "known", false),
                (8, "One each.", true)
            ]
        );
        assert_eq!(all[1].arrived, Some(now - 9));
        assert_eq!(all[2].until, Some(at("2026-12-30T07:59")));
    }

    #[test]
    fn reads_a_reset_that_is_planned_for_a_day() {
        let plan = |text: &str| {
            let status: Status = serde_json::from_value(serde_json::json!({"data": {
                "scheduled_reset": {"id": "3", "announced_at": "2026-12-29T00:58:05.000Z",
                    "scheduled_for": "2026-12-30T08:00:00.000Z", "reset_type": "regular",
                    "text": text, "thanks_count": 0}}}))
            .unwrap();
            status.data.scheduled_reset.unwrap().post().unwrap()
        };
        let reply = plan("@someone We will reset again tomorrow");
        assert_eq!(reply.text, "We will reset again tomorrow");
        let by = Some(at("2026-12-30T08:00"));
        assert_eq!(reply.due(), by);
        // A time in the wording says more than the day.
        let exact = plan("Reset tomorrow by 4pm PST");
        assert_eq!(exact.due(), Some(at("2026-12-30T00:00")));
        // The day stays known when another list has the same post without it.
        let now = at("2026-12-29T07:36");
        let merged = merge(vec![post(3, now, "")], vec![plan("Again tomorrow")], now);
        assert_eq!(merged[0].due(), by);
        let mut banked = post(3, now, "");
        banked.what = What::Saved;
        let merged = merge(vec![banked], vec![post(3, now, "Enjoy")], now);
        assert_eq!(
            (merged[0].text.as_str(), &merged[0].what),
            ("Enjoy", &What::Saved)
        );

        let none = serde_json::json!({"data": {"scheduled_reset": null}});
        let none: Status = serde_json::from_value(none).unwrap();
        assert!(none.data.scheduled_reset.is_none());
    }

    #[test]
    fn keeps_more_usage_until_its_end_and_an_old_last_reset() {
        let catalog = || {
            serde_json::from_value::<Catalog>(serde_json::json!({"providers": {"claude": {"events": [
                {"id": "1", "date": "2026-09-01T18:35:27Z", "kind": "reset", "note": "Reset for all."},
                {"id": "2", "date": "2026-09-04T20:08:45Z", "kind": "reset", "note": "Reset for all."},
                {"id": "3", "date": "2026-12-21T19:52:49Z", "kind": "policy",
                 "note": "Raised usage up to 2x until January 3 at 4pm PT."}]}}})).unwrap().posts()
        };
        let now = at("2026-12-29T09:00");
        let posts = merge(catalog(), vec![], now);
        assert_eq!(posts.len(), 2);
        let found = news(&posts, Service::Claude, true, now);
        assert_eq!(found.more.unwrap().amount, "Up to 2x");
        let last = found.last.unwrap();
        assert_eq!(last.state, State::Around);
        assert_eq!(last.notice.at, unix("2026-09-04T20:08:45Z"));
        assert_eq!(landed(&posts, Service::Claude, now), None);
        assert_eq!(merge(catalog(), vec![], at("2027-01-04T00:00")).len(), 1);
    }

    #[test]
    fn takes_the_wording_out_of_an_embedded_post() {
        let wording = |html: &str| Embed { html: html.into() }.wording();
        let html = r#"<blockquote class="x"><p lang="en" dir="ltr">Don&#39;t wait.<br>Q&amp;A at 4pm PST <a href="https://t.co/a1">https://t.co/a1</a></p>&mdash; T</blockquote>"#;
        assert_eq!(wording(html).unwrap(), "Don't wait. Q&A at 4pm PST");
        assert_eq!(wording("<b>none</b>"), None);
    }
}
