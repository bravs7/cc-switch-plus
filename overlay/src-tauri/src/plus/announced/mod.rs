//! Announced limit resets, and times with more usage than usual.
//!
//! `lists` asks public lists, `wording` takes times and amounts out of what they say. Whether
//! a reset has really arrived is only ever said by the accounts themselves.

mod lists;
mod wording;

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use super::readings::Service;
use super::{DAY, HOUR};
pub use lists::start;

/// Resets land up to a few hours before the time in the post, or before the post itself.
const AHEAD: i64 = 6 * HOUR;
/// Limits that are full later than this after its time have another reason.
const LATE: i64 = 12 * HOUR;
/// A reset takes a while to reach every account.
const SPREADS: i64 = HOUR / 4;
/// How long a saved reset is pointed out as new.
const SAVED_NEW: i64 = 3 * DAY;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    #[serde(rename = "tokenusage.dev")]
    TokenUsage,
    #[serde(rename = "tibosay.com")]
    TiboSay,
    #[serde(rename = "claude-resets.com")]
    ClaudeResets,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum What {
    Reset,
    /// Credited to the accounts, to be used when wanted. The limits stay as they are.
    Saved,
    /// More usage than usual for a while, with how much: "Up to 2x".
    More(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Post {
    service: Service,
    /// Number of the post on X.
    id: u64,
    at: i64,
    what: What,
    /// End of a saved reset or of more usage.
    until: Option<i64>,
    /// End of the day a reset is planned for, according to a list. The wording goes first.
    by: Option<i64>,
    /// When the accounts showed this reset.
    arrived: Option<i64>,
    text: String,
    source: Source,
}

impl Post {
    /// When the reset should be there at the latest. None if no time is known.
    fn due(&self) -> Option<i64> {
        wording::due(&self.text, self.at).or(self.by)
    }

    /// Announced for the next day, without a time.
    fn vague(&self) -> bool {
        self.due().is_none() && wording::tomorrow(&self.text)
    }

    /// Whether it is known what the post says. An alert alone can also be about a later time.
    fn known(&self) -> bool {
        !self.text.is_empty() || self.by.is_some() || self.source == Source::ClaudeResets
    }

    /// When accounts can show this reset.
    fn span(&self) -> RangeInclusive<i64> {
        match (wording::due(&self.text, self.at), self.by) {
            (Some(due), _) => self.at.max(due - AHEAD)..=due + LATE,
            (None, Some(by)) => self.at.max(by - DAY)..=by + LATE,
            // One that is seen right away is the one before.
            (None, None) if self.vague() => self.at + AHEAD..=self.at + 2 * DAY,
            (None, None) => self.at - AHEAD..=self.at + LATE,
        }
    }

    fn notice(&self, at: Option<i64>) -> Notice {
        Notice {
            at,
            url: format!("https://x.com/i/status/{}", self.id),
            text: self.text.clone(),
            source: self.source,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Notice {
    at: Option<i64>,
    url: String,
    /// Wording of the post.
    text: String,
    source: Source,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Next {
    /// Its time has passed, and no account has shown it yet.
    overdue: bool,
    #[serde(flatten)]
    notice: Notice,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct More {
    amount: String,
    #[serde(flatten)]
    notice: Notice,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Seen on the accounts at `at`.
    Arrived,
    /// Was there around `at` according to its post. No account has shown it.
    Around,
    /// A saved one from `at` that can no longer be used.
    Expired,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Last {
    state: State,
    #[serde(flatten)]
    notice: Notice,
}

/// What is known about a service.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct News {
    service: Service,
    /// The lists have answered lately, so nothing found means nothing announced.
    checked: bool,
    /// More usage than usual, until `at`.
    more: Option<More>,
    /// There by `at`, if a time is known.
    next: Option<Next>,
    last: Option<Last>,
    /// A new saved reset, to be used by `at` if that is known.
    saved: Option<Notice>,
}

fn resets(posts: &[Post], service: Service) -> impl Iterator<Item = &Post> {
    posts
        .iter()
        .filter(move |p| p.service == service && p.what == What::Reset)
}

/// Notes which resets the accounts have shown. `seen`: times that speak for a reset. Returns
/// whether anything changed.
pub fn settle(posts: &mut [Post], service: Service, seen: &[i64]) -> bool {
    // An account that is read late can fit two resets. A planned one leaves it to the earlier
    // one, but not to a later post that reports it as done.
    let taken: Vec<_> = resets(posts, service)
        .map(|p| (p.at, p.due().unwrap_or(p.at), p.span()))
        .collect();
    let mut changed = false;
    for post in posts.iter_mut().filter(|p| {
        p.service == service && p.what == What::Reset && p.arrived.is_none() && p.known()
    }) {
        let (posted, due, span) = (post.at, post.due(), post.span());
        let free = |at: &i64| {
            due.is_none_or(|due| {
                !taken.iter().any(|(before, other, span)| {
                    *before < posted && *other < due && span.contains(at)
                })
            })
        };
        post.arrived = seen
            .iter()
            .copied()
            .filter(|at| span.contains(at) && free(at))
            .min();
        changed |= post.arrived.is_some();
    }
    changed
}

pub fn news(posts: &[Post], service: Service, checked: bool, now: i64) -> News {
    let said = || resets(posts, service).filter(|p| p.at <= now && p.known());
    let open = |p: &&Post| p.arrived.is_none() && now < *p.span().end();
    // The first one still ahead, then one without a time, then one that is overdue.
    let next = said()
        .filter(|p| p.due().is_some() || p.vague())
        .filter(open)
        .min_by_key(|p| match p.due() {
            Some(due) if due > now => (0, due),
            None => (1, -p.at),
            Some(due) => (2, -due),
        });
    let last = said()
        .filter(|p| next.is_none_or(|next| p.id != next.id))
        .filter(|p| p.arrived.is_some() || !p.vague() && p.due().is_none_or(|due| due <= now))
        .max_by_key(|p| p.at);

    let others = || posts.iter().filter(|p| p.service == service && p.at <= now);
    let usable = |p: &Post| p.until.is_none_or(|until| now < until);
    let saved = others()
        .filter(|p| p.what == What::Saved)
        .max_by_key(|p| p.at);
    let expired = saved.filter(|p| !usable(p) && last.is_none_or(|last| p.at > last.at));

    News {
        service,
        checked,
        more: others()
            .filter_map(|p| match &p.what {
                What::More(amount) if usable(p) => Some((p, amount)),
                _ => None,
            })
            .max_by_key(|(p, _)| p.at)
            .map(|(p, amount)| More {
                amount: amount.clone(),
                notice: p.notice(p.until),
            }),
        next: next.map(|p| Next {
            overdue: p.due().is_some_and(|due| due <= now),
            notice: p.notice(p.due()),
        }),
        last: expired.or(last).map(|p| {
            let (state, at) = match (&p.what, p.arrived) {
                (What::Saved, _) => (State::Expired, p.at),
                (_, Some(arrived)) => (State::Arrived, arrived),
                _ => (State::Around, p.due().unwrap_or(p.at)),
            };
            Last {
                state,
                notice: p.notice(Some(at)),
            }
        }),
        saved: saved
            .filter(|p| usable(p) && now < p.at + SAVED_NEW)
            .map(|p| p.notice(p.until)),
    }
}

/// Whether a reset an account showed at `at` is one that was announced.
pub fn explains(posts: &[Post], service: Service, at: i64) -> bool {
    resets(posts, service).any(|p| p.span().contains(&at))
}

/// Since when the limits of a service may be full again. Older readings are out of date.
pub fn landed(posts: &[Post], service: Service, now: i64) -> Option<i64> {
    resets(posts, service)
        .map(|p| p.due().map_or(p.at, |due| due + SPREADS))
        .filter(|at| (now - DAY..=now).contains(at))
        .max()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::plus::unix;

    pub fn at(time: &str) -> i64 {
        unix(&format!("{time}:00Z")).unwrap()
    }
    pub fn post(id: u64, at: i64, text: &str) -> Post {
        Post {
            service: Service::Codex,
            id,
            at,
            what: What::Reset,
            until: None,
            by: None,
            arrived: None,
            text: text.into(),
            source: Source::TokenUsage,
        }
    }
    /// Time of the next reset, state and time of the last one.
    type Lines = (Option<Option<i64>>, Option<(State, i64)>);
    fn lines(posts: &[Post], seen: &[i64], now: i64) -> Lines {
        let mut posts = posts.to_vec();
        settle(&mut posts, Service::Codex, seen);
        let news = news(&posts, Service::Codex, true, now);
        (
            news.next.map(|n| n.notice.at),
            news.last.map(|l| (l.state, l.notice.at.unwrap())),
        )
    }

    #[test]
    fn names_the_next_reset_and_the_last_one() {
        let (now, due) = (at("2026-12-28T23:10"), at("2026-12-29T00:00"));
        let old = now - 23 * HOUR;
        let posts = [post(1, old, "all done"), post(2, now - 600, "by 4pm PST")];
        let last = Some((State::Arrived, old));
        assert_eq!(lines(&posts, &[old], now), (Some(Some(due)), last));
        // It can be there before its time.
        let early = due - 1800;
        assert_eq!(
            lines(&posts, &[old, early], due - 60),
            (None, Some((State::Arrived, early)))
        );
        // Overdue, until it is too late for it.
        assert_eq!(lines(&posts, &[old], due + 60), (Some(Some(due)), last));
        let later = due + LATE;
        let around = (None, Some((State::Around, due)));
        assert_eq!(lines(&posts, &[old], later), around);
        // Full for another reason, days later.
        assert_eq!(lines(&posts, &[old, later + 1], later + 2), around);
    }

    /// As on 29 December 2026: the next one was only named in a reply, for a day.
    #[test]
    fn a_late_reading_does_not_use_up_the_reset_that_is_still_ahead() {
        let mut plan = post(3, at("2026-12-29T00:58"), "We will reset again tomorrow");
        plan.by = Some(at("2026-12-30T08:00"));
        let by = Some(plan.by);
        let posts = [post(2, at("2026-12-28T23:03"), "a reset by 4pm PST"), plan];
        // The computer was asleep, the accounts are read in the morning.
        let seen = at("2026-12-29T09:00");
        assert_eq!(
            lines(&posts, &[seen], seen + 60),
            (by, Some((State::Arrived, seen)))
        );
        let there = at("2026-12-30T00:10");
        assert_eq!(
            lines(&posts, &[seen, there], there + 60),
            (None, Some((State::Arrived, there)))
        );
        // The one before is overdue: the one ahead goes first.
        assert_eq!(
            lines(&posts, &[], seen),
            (by, Some((State::Around, at("2026-12-29T00:00"))))
        );
    }

    #[test]
    fn a_post_that_reports_a_reset_does_not_leave_it_open() {
        let posts = [
            post(1, at("2026-12-28T23:03"), "a reset by 4pm PST"),
            post(2, at("2026-12-28T23:40"), "All done"),
        ];
        let seen = at("2026-12-28T23:30");
        let last = Some((State::Arrived, seen));
        assert_eq!(lines(&posts, &[seen], seen + HOUR / 3), (None, last));
    }

    #[test]
    fn what_was_seen_stays_known() {
        let now = at("2026-12-19T22:30");
        let mut posts = [post(1, now - 60, "Back to 100%.")];
        // The post can follow the reset it reports.
        assert!(settle(&mut posts, Service::Codex, &[now - HOUR]));
        assert!(!settle(&mut posts, Service::Codex, &[now]));
        let last = news(&posts, Service::Codex, true, now + 9 * DAY).last;
        assert_eq!(last.unwrap().notice.at, Some(now - HOUR));
        posts[0].arrived = None;
        assert!(!settle(&mut posts, Service::Codex, &[now - 20 * HOUR]));
        assert!(!settle(&mut posts, Service::Claude, &[now]));
    }

    #[test]
    fn claims_no_reset_that_is_only_announced() {
        let now = at("2026-12-22T10:00");
        // No time given: named as the next one, for as long as it can still come.
        let posts = [post(1, now - HOUR, "Tomorrow we reset again.")];
        assert_eq!(lines(&posts, &[], now), (Some(None), None));
        assert_eq!(lines(&posts, &[], now + 2 * DAY), (None, None));
        // Seen right after the post: that was the one it reports as done.
        assert_eq!(lines(&posts, &[now - HOUR / 2], now), (Some(None), None));
        let there = now + 20 * HOUR;
        let last = Some((State::Arrived, there));
        assert_eq!(lines(&posts, &[there], there), (None, last));
        // An alert whose wording is not known yet.
        assert_eq!(
            lines(&[post(1, now - 60, "")], &[now - 90], now),
            (None, None)
        );
        assert_eq!(lines(&[], &[now], now), (None, None));
    }

    #[test]
    fn a_saved_reset_is_new_for_a_while_and_expires_at_its_end() {
        let now = at("2026-12-22T10:00");
        let mut posts = [post(1, now - HOUR, "One for everyone")];
        posts[0].what = What::Saved;
        let look = |posts: &[Post], now| {
            let news = news(posts, Service::Codex, true, now);
            (news.saved.map(|s| s.at), news.last.map(|l| l.state))
        };
        assert_eq!(look(&posts, now), (Some(None), None));
        // Without a known end nobody can say it has expired.
        assert_eq!(look(&posts, now + 30 * DAY), (None, None));
        let end = now + 30 * DAY;
        posts[0].until = Some(end);
        assert_eq!(look(&posts, now), (Some(Some(end)), None));
        assert_eq!(look(&posts, now + 4 * DAY), (None, None));
        assert_eq!(look(&posts, end), (None, Some(State::Expired)));
        // Unless there was another one since.
        let posts = [posts[0].clone(), post(2, now + 1, "all done")];
        assert_eq!(look(&posts, end), (None, Some(State::Around)));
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
        assert!(explains(&posts, Service::Codex, due + HOUR));
        assert!(!explains(&posts, Service::Codex, due + DAY));
    }

    /// The interface reads these names.
    #[test]
    fn news_has_the_shape_the_interface_expects() {
        let now = at("2026-12-29T09:00");
        let mut posts = [
            post(1, now - DAY, "a"),
            post(2, now - 60, "b"),
            post(3, now - HOUR, "by 12:30am PT"),
        ];
        posts[1].what = What::More("Up to 2x".into());
        posts[1].until = Some(now + DAY);
        let notice = |id: u64, at, text| {
            serde_json::json!({
                "at": at, "text": text, "source": "tokenusage.dev",
                "url": format!("https://x.com/i/status/{id}"),
            })
        };
        let mut more = notice(2, now + DAY, "b");
        more["amount"] = "Up to 2x".into();
        let mut last = notice(1, now - DAY, "a");
        last["state"] = "around".into();
        let mut next = notice(3, now - HOUR / 2, "by 12:30am PT");
        next["overdue"] = true.into();
        assert_eq!(
            serde_json::to_value(news(&posts, Service::Codex, false, now)).unwrap(),
            serde_json::json!({"service": "codex", "checked": false, "more": more,
                "next": next, "last": last, "saved": null})
        );
    }
}
