//! Announced limit resets, from public lists. The requests carry nothing about the user.
//!
//! - tokenusage.dev names a Codex announcement within a minute. Its wording comes from the
//!   service X offers for embedding a public post.
//! - tibosay.com also reads replies on X and knows a reset that is planned for a day.
//! - claude-resets.com (CC BY 4.0) covers Claude, Codex and Antigravity, with the wording.
//!
//! Whether a reset has really arrived is only ever said by the accounts themselves.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::LazyLock;
use std::time::Duration;

use chrono::{DateTime, Datelike, Days, FixedOffset, NaiveDate, NaiveTime, TimeZone, Utc};
use regex::Regex;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tauri::AppHandle;

use super::accounts;
use super::readings::Service;
use super::{now, with};

const HOUR: i64 = 3600;
/// Older posts are of no use.
const KEPT: i64 = 7 * 24 * HOUR;
const DAY: i64 = 24 * HOUR;
/// A saved reset is there to be used later. It stays on the page for a while.
const SAVED_SHOWN: i64 = 72 * HOUR;
/// Resets land up to a few hours before the time in the post, or before the post itself.
const AHEAD: i64 = 6 * HOUR;
/// Limits that are full later than this after its time have another reason.
const LATE: i64 = 12 * HOUR;
/// A reset takes a while to reach every account.
const SPREADS: i64 = 15 * 60;

const FIRST: Duration = Duration::from_secs(8);
const EVERY: Duration = Duration::from_secs(15 * 60);
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum Source {
    #[serde(rename = "tokenusage.dev")]
    TokenUsage,
    #[serde(rename = "tibosay.com")]
    TiboSay,
    #[serde(rename = "claude-resets.com")]
    ClaudeResets,
}

#[derive(Clone, Debug)]
pub struct Post {
    service: Service,
    /// Number of the post on X.
    id: u64,
    at: i64,
    /// Credited to the accounts, to be used when wanted. The limits stay as they are.
    saved: bool,
    until: Option<i64>,
    /// End of the day it is planned for, according to the list. The wording goes first.
    by: Option<i64>,
    text: String,
    source: Source,
}

impl Post {
    fn due(&self) -> Option<i64> {
        if self.saved {
            return None;
        }
        due(&self.text, self.at).or(self.by)
    }

    /// When accounts can show this reset.
    fn span(&self) -> RangeInclusive<i64> {
        match (due(&self.text, self.at), self.by) {
            (Some(due), _) => self.at.max(due - AHEAD)..=due + LATE,
            (None, Some(by)) => self.at.max(by - DAY)..=by + LATE,
            (None, None) => self.at - AHEAD..=self.at + LATE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Will be there by `at`.
    Expected,
    /// Should have been there by `at`, no account has shown it yet.
    Due,
    /// Was there around `at` according to its post. No account has shown it.
    Announced,
    /// Seen on the accounts at `at`.
    Arrived,
    /// To be used when wanted, until `at` if that is known.
    Saved,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Announced {
    service: Service,
    kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    at: Option<i64>,
    url: String,
    text: String,
    source: Source,
}

/// What to show for a service: the next reset, the last one, and a saved one to be used.
/// `seen`: when accounts of the service were found full, or with a week that began anew.
pub fn shown(posts: &[Post], service: Service, seen: &[i64], now: i64) -> Vec<Announced> {
    let (saved, resets): (Vec<_>, Vec<_>) = posts
        .iter()
        .filter(|p| p.service == service && p.at <= now)
        .partition(|p| p.saved);
    let arrived = |p: &Post| {
        let span = p.span();
        seen.iter().copied().filter(|at| span.contains(at)).min()
    };
    let say = |p: &Post, kind, at| Announced {
        service,
        kind,
        at,
        url: format!("https://x.com/i/status/{}", p.id),
        text: p.text.clone(),
        source: p.source,
    };

    let mut next = None;
    let mut last: Option<&Post> = None;
    for post in resets {
        match post.due().filter(|_| arrived(post).is_none()) {
            Some(due) if due > now => {
                if next.is_none_or(|(_, first)| due < first) {
                    next = Some((post, due));
                }
            }
            _ if last.is_none_or(|p| post.at > p.at) => last = Some(post),
            _ => {}
        }
    }
    let mut all = Vec::new();
    if let Some((post, due)) = next {
        all.push(say(post, Kind::Expected, Some(due)));
    }
    if let Some(post) = last {
        let (kind, at) = match (arrived(post), post.due()) {
            (Some(seen), _) => (Kind::Arrived, seen),
            (None, Some(due)) if now < due + LATE => (Kind::Due, due),
            (None, due) => (Kind::Announced, due.unwrap_or(post.at)),
        };
        all.push(say(post, kind, Some(at)));
    }
    let open = |p: &&Post| now < (p.at + SAVED_SHOWN).min(p.until.unwrap_or(i64::MAX));
    if let Some(post) = saved.into_iter().filter(open).max_by_key(|p| p.at) {
        all.push(say(post, Kind::Saved, post.until));
    }
    all
}

/// Since when the limits of a service may be full again. Older readings are out of date.
pub fn landed(posts: &[Post], service: Service, now: i64) -> Option<i64> {
    posts
        .iter()
        .filter(|p| p.service == service && !p.saved)
        .map(|p| p.due().map_or(p.at, |due| due + SPREADS))
        .filter(|at| (now - DAY..=now).contains(at))
        .max()
}

/// The time a post names for a reset. None unless it is written out: nothing is guessed.
fn due(text: &str, posted: i64) -> Option<i64> {
    static HOURS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bwithin the next (\d\d?) hours\b").unwrap());
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(1[0-2]|[1-9])(?::([0-5]\d))? ?([ap])m \(?(P[SD]?T|UTC|GMT)\b").unwrap()
    });
    static DAY_ENDS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\b(?i:by|before) (?:EOD\b|(?i:midnight P[SD]?T\b))").unwrap()
    });
    static TOMORROW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\btomorrow\b").unwrap());
    static WEEKDAY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(mon|tues|wednes|thurs|fri|satur|sun)day\b").unwrap());

    if let Some(hours) = HOURS.captures(text) {
        return Some(posted + hours[1].parse::<i64>().ok()? * HOUR);
    }
    let clock = CLOCK.captures(text);
    let utc = clock
        .as_ref()
        .is_some_and(|c| !c[4].to_ascii_uppercase().starts_with('P'));
    let zone = if utc {
        FixedOffset::east_opt(0)?
    } else {
        pacific(posted)?
    };
    let local = zone.timestamp_opt(posted, 0).single()?;
    let mut day = local.date_naive();
    if TOMORROW.is_match(text) {
        day = day + Days::new(1);
    } else if let Some(name) = WEEKDAY.find(text) {
        let wanted: chrono::Weekday = name.as_str().parse().ok()?;
        let ahead =
            (7 + wanted.num_days_from_monday() - local.weekday().num_days_from_monday()) % 7;
        day = day + Days::new(ahead.into());
    }
    let time = match clock {
        Some(c) => {
            let hour = c[1].parse::<u32>().ok()? % 12;
            let half = if c[3].eq_ignore_ascii_case("p") {
                12
            } else {
                0
            };
            let minute = c.get(2).map_or(Ok(0), |m| m.as_str().parse()).ok()?;
            NaiveTime::from_hms_opt(hour + half, minute, 0)?
        }
        None if DAY_ENDS.is_match(text) => {
            day = day + Days::new(1);
            NaiveTime::MIN
        }
        None => return None,
    };
    let due = zone.from_local_datetime(&day.and_time(time)).single()?;
    // A time that had passed already is about a reset that is done.
    Some(due.timestamp()).filter(|due| *due > posted)
}

/// Pacific time: daylight saving from the second Sunday of March to the first of November.
/// Posts say "PST" all year and mean the time on the clock.
fn pacific(at: i64) -> Option<FixedOffset> {
    let at = DateTime::<Utc>::from_timestamp(at, 0)?.naive_utc();
    let sunday = |month, nth| {
        NaiveDate::from_weekday_of_month_opt(at.year(), month, chrono::Weekday::Sun, nth)
    };
    let summer = sunday(3, 2)?.and_hms_opt(10, 0, 0)?..sunday(11, 1)?.and_hms_opt(9, 0, 0)?;
    FixedOffset::west_opt(if summer.contains(&at) { 7 } else { 8 } * 3600)
}

fn unix(time: &str) -> Option<i64> {
    Some(DateTime::parse_from_rfc3339(time).ok()?.timestamp())
}

#[derive(Deserialize)]
struct Catalog {
    providers: HashMap<String, Provider>,
}
#[derive(Deserialize)]
struct Provider {
    events: Vec<Event>,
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

fn from_catalog(catalog: Catalog, now: i64) -> Vec<Post> {
    let mut posts = Vec::new();
    for (name, provider) in catalog.providers {
        let service = match name.as_str() {
            "claude" => Service::Claude,
            "codex" => Service::Codex,
            "gemini" => Service::Agy,
            _ => continue,
        };
        posts.extend(provider.events.into_iter().filter_map(|e| {
            Some(Post {
                service,
                id: e.id.parse().ok()?,
                at: unix(&e.date).filter(|at| e.kind == "reset" && now - at < KEPT)?,
                saved: e.reset_type.as_deref() == Some("banked"),
                until: e.usable_until.as_deref().and_then(unix),
                by: None,
                text: e.note.unwrap_or_default(),
                source: Source::ClaudeResets,
            })
        }));
    }
    posts
}

#[derive(Deserialize)]
struct Alerts {
    resets: Vec<Alert>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Alert {
    post_id: String,
    posted_at: String,
    reset_type: Option<String>,
}

fn from_alerts(alerts: Alerts, now: i64) -> Vec<Post> {
    let post = |a: Alert| {
        Some(Post {
            service: Service::Codex,
            id: a.post_id.parse().ok()?,
            at: unix(&a.posted_at).filter(|at| now - at < KEPT)?,
            saved: a.reset_type.as_deref() == Some("banked"),
            until: None,
            by: None,
            text: String::new(),
            source: Source::TokenUsage,
        })
    };
    alerts.resets.into_iter().filter_map(post).collect()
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

fn from_plan(plan: Plan, now: i64) -> Option<Post> {
    let at = unix(&plan.announced_at).filter(|at| now - at < KEPT)?;
    Some(Post {
        service: Service::Codex,
        id: plan.id.parse().ok()?,
        at,
        saved: plan.reset_type.as_deref() == Some("banked"),
        until: None,
        by: plan
            .scheduled_for
            .as_deref()
            .and_then(unix)
            .filter(|by| *by > at),
        // A reply starts with the names of the people it answers.
        text: plan
            .text
            .split_whitespace()
            .skip_while(|word| word.starts_with('@'))
            .collect::<Vec<_>>()
            .join(" "),
        source: Source::TiboSay,
    })
}

#[derive(Deserialize)]
struct Embed {
    html: String,
}

/// The wording of a post, without markup and shortened links.
fn wording(html: &str) -> Option<String> {
    static BODY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<p[^>]*>(.*?)</p>").unwrap());
    static MARKUP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<[^>]*>|https://t\.co/\w+|pic\.twitter\.com/\w+").unwrap());
    let text = MARKUP.replace_all(BODY.captures(html)?.get(1)?.as_str(), " ");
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

async fn get<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    let request = crate::proxy::http_client::get().get(url).timeout(TIMEOUT);
    let mut answer = request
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

/// New posts first, known ones after them. The first one with a wording counts.
fn merge(new: Vec<Post>, known: Vec<Post>, now: i64) -> Vec<Post> {
    let mut all: Vec<Post> = Vec::new();
    for post in new.into_iter().chain(known) {
        if now - post.at >= KEPT {
            continue;
        }
        match all.iter_mut().find(|p| p.id == post.id) {
            Some(same) => {
                let by = same.by.or(post.by);
                if same.text.is_empty() {
                    *same = post;
                }
                same.by = by;
            }
            None => all.push(post),
        }
    }
    all
}

async fn read(app: &AppHandle) {
    // The same switch that keeps limits from being asked for in the background.
    if crate::settings::get_settings().official_quota_manual_only {
        return;
    }
    let accounts = accounts::list(app).await;
    if accounts.is_empty() {
        return;
    }
    let codex = accounts.iter().any(|a| a.service == Service::Codex);
    let (catalog, alerts, status) = tokio::join!(
        get::<Catalog>("https://claude-resets.com/api/resets"),
        async {
            match codex {
                true => get::<Alerts>("https://tokenusage.dev/api/resets").await,
                false => Ok(Alerts { resets: vec![] }),
            }
        },
        async {
            match codex {
                true => Some(get::<Status>("https://tibosay.com/api/codex/v1/status").await),
                false => None,
            }
        }
    );
    let now = now();
    let mut known = with(|plus| plus.posts.clone());
    let mut new = Vec::new();
    match alerts {
        Ok(alerts) => new.extend(from_alerts(alerts, now)),
        Err(error) => log::info!("[Plus] tokenusage.dev: {error}"),
    }
    match status {
        Some(Ok(status)) => {
            // A plan the list has taken back or replaced no longer counts.
            known.retain(|p| p.source != Source::TiboSay || p.due().is_none_or(|due| due <= now));
            new.extend(status.data.scheduled_reset.and_then(|p| from_plan(p, now)));
        }
        Some(Err(error)) => log::info!("[Plus] tibosay.com: {error}"),
        None => {}
    }
    match catalog {
        Ok(catalog) => new.extend(from_catalog(catalog, now)),
        Err(error) => log::info!("[Plus] claude-resets.com: {error}"),
    }
    let mut posts = merge(new, known, now);
    for post in posts.iter_mut().filter(|p| p.text.is_empty()) {
        let url = format!(
            "https://publish.x.com/oembed?url=https%3A%2F%2Fx.com%2Fi%2Fstatus%2F{}&omit_script=1&dnt=1",
            post.id
        );
        match get::<Embed>(&url).await {
            Ok(embed) => post.text = wording(&embed.html).unwrap_or_default(),
            Err(error) => log::info!("[Plus] post on X: {error}"),
        }
    }
    with(|plus| plus.posts = posts);
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST).await;
        loop {
            read(&app).await;
            tokio::time::sleep(EVERY).await;
        }
    });
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn at(time: &str) -> i64 {
        unix(&format!("{time}:00Z")).unwrap()
    }
    pub fn post(id: u64, at: i64, text: &str) -> Post {
        Post {
            service: Service::Codex,
            id,
            at,
            saved: false,
            until: None,
            by: None,
            text: text.into(),
            source: Source::TokenUsage,
        }
    }
    fn lines(posts: &[Post], seen: &[i64], now: i64) -> Vec<(Kind, i64)> {
        let all = shown(posts, Service::Codex, seen, now);
        all.iter().map(|a| (a.kind, a.at.unwrap_or(0))).collect()
    }

    /// Posted, wording as used in real announcements, time meant (all UTC).
    #[test]
    fn reads_the_time_a_post_names() {
        for (posted, text, meant) in [
            (
                "2026-12-28T23:03",
                "a reset by 4pm PST.",
                "2026-12-29T00:00",
            ),
            (
                "2026-12-27T01:21",
                "Tomorrow another one. Lands by 4pm PST.",
                "2026-12-28T00:00",
            ),
            (
                "2026-12-19T05:41",
                "Reset landing tomorrow by 4pm PST.",
                "2026-12-20T00:00",
            ),
            (
                "2026-12-25T19:39",
                "Reset lands before 1pm PST today.",
                "2026-12-25T21:00",
            ),
            (
                "2026-10-02T02:14",
                "Reset tomorrow 10am PST for all",
                "2026-10-02T17:00",
            ),
            (
                "2026-10-15T04:56",
                "Landing within the next 2 hours",
                "2026-10-15T06:56",
            ),
            ("2026-10-25T03:40", "By midnight PST", "2026-10-25T07:00"),
            (
                "2026-10-10T22:16",
                "Global reset by EOD.",
                "2026-10-11T07:00",
            ),
            (
                "2026-12-01T20:00",
                "Reset on Friday, 9:30 am PT",
                "2026-12-04T17:30",
            ),
            ("2026-12-01T20:00", "Reset at 11 pm UTC", "2026-12-01T23:00"),
        ] {
            assert_eq!(due(text, at(posted)), Some(at(meant)), "{text}");
        }
    }

    #[test]
    fn guesses_no_time() {
        let posted = at("2026-12-28T00:04");
        for text in [
            "",
            "At 4pm PST today, something was pressed.",
            "Last night around 2am to 4am we had an outage. We reset.",
            "Reset in the next few hours",
            "Back to 100%",
            "Tomorrow we reset again",
        ] {
            assert_eq!(due(text, posted), None, "{text}");
        }
    }

    #[test]
    fn names_the_next_reset_and_the_last_one() {
        let (now, due) = (at("2026-12-28T23:10"), at("2026-12-29T00:00"));
        let old = now - 23 * HOUR;
        let posts = [post(1, old, "all done"), post(2, now - 600, "by 4pm PST")];
        let last = (Kind::Arrived, old);
        assert_eq!(lines(&posts, &[old], now), [(Kind::Expected, due), last]);
        // It can be there before its time.
        let early = due - 1800;
        assert_eq!(
            lines(&posts, &[old, early], due - 60),
            [(Kind::Arrived, early)]
        );
        assert_eq!(lines(&posts, &[old], due + 60), [(Kind::Due, due)]);
        let later = due + LATE;
        assert_eq!(lines(&posts, &[old], later), [(Kind::Announced, due)]);
        // Full for another reason, days later.
        assert_eq!(
            lines(&posts, &[later + 1], later + 2),
            [(Kind::Announced, due)]
        );
    }

    /// As on 29 December 2026: the next one was only named in a reply, for a day.
    #[test]
    fn knows_a_reset_that_is_planned_for_a_day() {
        let now = at("2026-12-29T07:36");
        let plan = |text: &str| {
            let status: Status = serde_json::from_value(serde_json::json!({"data": {
                "scheduled_reset": {"id": "3", "announced_at": "2026-12-29T00:58:05.000Z",
                    "scheduled_for": "2026-12-30T08:00:00.000Z", "reset_type": "regular",
                    "text": text, "thanks_count": 0}}}))
            .unwrap();
            from_plan(status.data.scheduled_reset.unwrap(), now).unwrap()
        };
        let reply = plan("@someone We will reset again tomorrow");
        assert_eq!(reply.text, "We will reset again tomorrow");
        let posts = [post(2, at("2026-12-28T23:03"), "a reset by 4pm PST"), reply];
        let (seen, by) = (at("2026-12-28T23:29"), at("2026-12-30T08:00"));
        assert_eq!(
            lines(&posts, &[seen], now),
            [(Kind::Expected, by), (Kind::Arrived, seen)]
        );
        let there = at("2026-12-30T00:10");
        assert_eq!(
            lines(&posts, &[seen, there], there + 60),
            [(Kind::Arrived, there)]
        );
        // A time in the wording says more than the day.
        let exact = plan("Reset tomorrow by 4pm PST");
        assert_eq!(exact.due(), Some(at("2026-12-30T00:00")));
        // The day stays known when another list has the same post without it.
        let merged = merge(vec![post(3, now, "")], vec![plan("Again tomorrow")], now);
        assert_eq!(merged[0].due(), Some(by));

        let none = serde_json::json!({"data": {"scheduled_reset": null}});
        let none: Status = serde_json::from_value(none).unwrap();
        assert!(none.data.scheduled_reset.is_none());
    }

    #[test]
    fn a_post_can_follow_the_reset_it_reports() {
        let now = at("2026-12-19T22:30");
        let posts = [post(1, now - 60, "Back to 100%.")];
        let seen = now - HOUR;
        assert_eq!(lines(&posts, &[seen], now), [(Kind::Arrived, seen)]);
        assert_eq!(
            lines(&posts, &[now - 20 * HOUR], now),
            [(Kind::Announced, now - 60)]
        );
        assert_eq!(shown(&posts, Service::Claude, &[seen], now), []);
    }

    #[test]
    fn a_saved_reset_is_shown_with_its_end_and_makes_no_reading_old() {
        let now = at("2026-12-22T10:00");
        let mut posts = [post(1, now - HOUR, "use it by December 24 at 11:59pm PT")];
        posts[0].saved = true;
        assert_eq!(lines(&posts, &[now], now), [(Kind::Saved, 0)]);
        posts[0].until = Some(now + HOUR);
        assert_eq!(lines(&posts, &[], now), [(Kind::Saved, now + HOUR)]);
        assert_eq!(lines(&posts, &[], now + HOUR), []);
        assert_eq!(landed(&posts, Service::Codex, now), None);
    }

    #[test]
    fn readings_from_before_a_reset_are_out_of_date() {
        let due = at("2026-12-29T00:00");
        let posts = [post(1, due - HOUR, "a reset by 4pm PST")];
        assert_eq!(landed(&posts, Service::Codex, due), None);
        let there = due + SPREADS;
        assert_eq!(landed(&posts, Service::Codex, there), Some(there));
        assert_eq!(landed(&posts, Service::Claude, there), None);
        assert_eq!(landed(&posts, Service::Codex, there + DAY + 1), None);
    }

    #[test]
    fn reads_both_lists_and_keeps_known_wording() {
        let now = at("2026-12-29T00:40");
        let catalog = serde_json::from_value(serde_json::json!({"meta": {}, "providers": {
            "claude": {"name": "Claude", "events": [
                {"id": "7", "date": "2026-12-28T10:00:00Z", "kind": "policy"},
                {"id": "8", "date": "2026-12-28T10:00:00Z", "kind": "reset", "resetType": "banked",
                 "usableUntil": "2026-12-30T07:59:00Z", "note": "One each."},
                {"id": "page", "date": "2026-12-28T10:00:00Z", "kind": "reset"},
                {"id": "9", "date": "2026-09-01T10:00:00Z", "kind": "reset"}]},
            "codex": {"events": [
                {"id": "5", "date": "2026-12-28T00:04:56Z", "kind": "reset", "note": "Done."}]},
            "grok": {"events": [{"id": "4", "date": "2026-12-28T10:00:00Z", "kind": "reset"}]},
        }}))
        .unwrap();
        let alerts = serde_json::from_value(serde_json::json!({"resets": [
            {"postId": "5", "postedAt": "2026-12-28T00:04:56.000Z", "resetType": "automatic"},
            {"postId": "6", "postedAt": "2026-12-28T23:03:48.000Z", "resetType": null},
        ]}))
        .unwrap();
        let mut new = from_alerts(alerts, now);
        new.extend(from_catalog(catalog, now));
        let mut all = merge(new, vec![post(6, now - HOUR, "known")], now);
        all.sort_by_key(|p| p.id);
        let short: Vec<_> = all
            .iter()
            .map(|p| (p.id, p.text.as_str(), p.saved))
            .collect();
        assert_eq!(
            short,
            [
                (5, "Done.", false),
                (6, "known", false),
                (8, "One each.", true)
            ]
        );
        assert_eq!(all[2].until, Some(at("2026-12-30T07:59")));
    }

    #[test]
    fn takes_the_wording_out_of_an_embedded_post() {
        let html = r#"<blockquote class="x"><p lang="en" dir="ltr">Don&#39;t wait.<br>Q&amp;A at 4pm PST <a href="https://t.co/a1">https://t.co/a1</a></p>&mdash; T</blockquote>"#;
        assert_eq!(wording(html).unwrap(), "Don't wait. Q&A at 4pm PST");
        assert_eq!(wording("<b>none</b>"), None);
    }
}
