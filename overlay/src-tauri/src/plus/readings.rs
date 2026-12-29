//! The last limits of every account.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::choose::{Candidate, Window};
use super::{unix, DAY, HOUR};
use crate::services::subscription::{
    SubscriptionQuota, TIER_FIVE_HOUR, TIER_MONTHLY, TIER_SEVEN_DAY, TIER_THIRTY_DAY,
};
use crate::services::subscription_agy::{TIER_AGY_GEMINI_FIVE_HOUR, TIER_AGY_GEMINI_WEEKLY};

/// A reading older than this is not used for advice: the account may have been used elsewhere.
pub const USABLE: i64 = 3 * HOUR;
const WEEK: i64 = 7 * DAY;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    Codex,
    Claude,
    Agy,
}

impl Service {
    pub const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::Agy];

    /// How much of the weekly limit one full five-hour window takes. Codex: measured.
    pub fn short_in_long(self) -> f64 {
        match self {
            Self::Claude => 0.12,
            _ => 0.16,
        }
    }

    pub fn auth_provider(self) -> &'static str {
        match self {
            Self::Codex => "codex_oauth",
            Self::Claude => "claude_official",
            Self::Agy => "agy_oauth",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    short: Option<Window>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    long: Option<Window>,
    /// The long limit is one of 30 days or a month.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    monthly: bool,
    /// Saved resets there are to use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credits: Option<usize>,
    /// When the long limit last began anew before its time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub early_reset: Option<i64>,
    /// When the week that is being used began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    began: Option<i64>,
}

impl Reading {
    pub fn from_quota(quota: &SubscriptionQuota) -> Option<Self> {
        if !quota.success {
            return None;
        }
        let window = |names: &[&str]| {
            names.iter().find_map(|name| {
                let tier = quota.tiers.iter().find(|t| t.name == *name)?;
                let left = 100. - tier.utilization;
                left.is_finite().then(|| Window {
                    left: left.clamp(0., 100.),
                    resets_at: tier.resets_at.as_deref().and_then(unix),
                })
            })
        };
        let week = window(&[TIER_SEVEN_DAY, TIER_AGY_GEMINI_WEEKLY]);
        let reading = Self {
            at: quota.queried_at? / 1000,
            short: window(&[TIER_FIVE_HOUR, TIER_AGY_GEMINI_FIVE_HOUR]),
            long: week.or_else(|| window(&[TIER_THIRTY_DAY, TIER_MONTHLY])),
            monthly: week.is_none(),
            credits: quota.reset_credits.as_ref().map(|c| c.expires_at.len()),
            early_reset: None,
            // Without any use the end only moves along with the clock.
            began: week
                .filter(|w| w.left < 100.)
                .and_then(|w| Some(w.resets_at? - WEEK)),
        };
        (reading.short.is_some() || reading.long.is_some()).then_some(reading)
    }

    /// Whether the long limit was reset since `old`, before its time. More left until the same
    /// end is only a larger limit, and a saved reset is one the user has asked for.
    fn began_early(&self, old: &Self) -> bool {
        let (Some(before), Some(after)) = (old.long, self.long) else {
            return false;
        };
        let used = matches!((old.credits, self.credits), (Some(a), Some(b)) if b < a);
        self.monthly == old.monthly
            && !used
            && after.left > before.left
            && before.resets_at.is_some_and(|end| {
                end > self.at + HOUR && after.resets_at.is_none_or(|new| new > end + HOUR)
            })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Readings(BTreeMap<Service, BTreeMap<String, Reading>>);

impl Readings {
    pub fn get(&self, service: Service, id: &str) -> Option<&Reading> {
        self.0.get(&service)?.get(id)
    }

    /// Times that speak for a reset of the whole service: a limit began anew before its time,
    /// or no account is left with a week from before. A single account shows nothing by that:
    /// its week also begins anew on its own.
    pub fn signs_of_reset(&self, service: Service) -> Vec<i64> {
        let Some(accounts) = self.0.get(&service) else {
            return vec![];
        };
        let began: Vec<_> = accounts.values().filter_map(|r| r.began).collect();
        let first = began.iter().copied().min().filter(|_| began.len() > 1);
        let early = accounts.values().filter_map(|r| r.early_reset);
        first.into_iter().chain(early).collect()
    }

    /// The latest early reset on any account of the service. The others may have it too.
    pub fn last_early_reset(&self, service: Service) -> Option<i64> {
        let accounts = self.0.get(&service)?;
        accounts.values().filter_map(|r| r.early_reset).max()
    }

    /// Takes a reading over if it is newer. Returns whether anything changed.
    pub fn put(&mut self, service: Service, id: &str, mut new: Reading) -> bool {
        let accounts = self.0.entry(service).or_default();
        if let Some(old) = accounts.get(id) {
            if new.at <= old.at {
                return false;
            }
            new.early_reset = if new.began_early(old) {
                // The new week can only have begun after the reset, so it comes closer to its
                // time than a reading that was taken later.
                Some(
                    new.began
                        .map_or(new.at, |began| began.clamp(old.at, new.at)),
                )
            } else {
                old.early_reset
            };
        }
        accounts.insert(id.to_string(), new);
        true
    }

    /// Drops accounts that are no longer signed in, and readings from a clock that was ahead.
    pub fn keep(&mut self, service: Service, ids: &[&str], now: i64) -> bool {
        let Some(accounts) = self.0.get_mut(&service) else {
            return false;
        };
        let before = accounts.len();
        accounts.retain(|id, r| ids.contains(&id.as_str()) && r.at <= now + HOUR);
        accounts.len() != before
    }

    pub fn candidate(&self, service: Service, id: &str, now: i64) -> Option<Candidate> {
        let reading = self.get(service, id)?;
        // Antigravity only reports the account in use. The others keep their last reading.
        if service != Service::Agy && now - reading.at > USABLE {
            return None;
        }
        Some(Candidate {
            id: id.to_string(),
            short: reading.short,
            long: reading.long,
        })
    }

    /// The long limit as it is now.
    pub fn long(&self, service: Service, id: &str, now: i64) -> Option<Window> {
        Some(self.get(service, id)?.long?.at(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_800_000_000;

    pub(crate) fn quota(at: i64, tiers: &[(&str, f64, i64)]) -> SubscriptionQuota {
        let tiers: Vec<_> = tiers
            .iter()
            .map(|(name, used, end)| {
                serde_json::json!({
                    "name": name, "utilization": used,
                    "resetsAt": chrono::DateTime::from_timestamp(*end, 0).unwrap().to_rfc3339(),
                    "usedValueUsd": null, "maxValueUsd": null,
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "tool": "codex_oauth", "credentialStatus": "valid", "credentialMessage": null,
            "success": true, "tiers": tiers, "extraUsage": null, "error": null,
            "queriedAt": at * 1000,
        }))
        .unwrap()
    }
    fn reading(at: i64, used: f64, end: i64) -> Reading {
        Reading::from_quota(&quota(at, &[("seven_day", used, end)])).unwrap()
    }

    #[test]
    fn reads_the_two_main_windows_only() {
        let read = Reading::from_quota(&quota(
            NOW,
            &[
                ("seven_day_opus", 99., NOW + 9),
                ("five_hour", 10., NOW + 60),
                ("seven_day", 35., NOW + 600),
            ],
        ))
        .unwrap();
        assert_eq!(read.short.unwrap().left, 90.);
        assert_eq!(read.long.unwrap().left, 65.);
        assert_eq!(read.long.unwrap().resets_at, Some(NOW + 600));
    }

    #[test]
    fn a_failed_or_empty_answer_is_no_reading() {
        let mut failed = quota(NOW, &[("seven_day", 1., NOW + 9)]);
        failed.success = false;
        assert!(Reading::from_quota(&failed).is_none());
        assert!(Reading::from_quota(&quota(NOW, &[])).is_none());
    }

    #[test]
    fn older_readings_never_replace_newer_ones() {
        let mut all = Readings::default();
        assert!(all.put(Service::Codex, "a", reading(NOW, 40., NOW + 90_000)));
        assert!(!all.put(Service::Codex, "a", reading(NOW - 5, 10., NOW + 90_000)));
        assert_eq!(all.long(Service::Codex, "a", NOW).unwrap().left, 60.);
    }

    #[test]
    fn only_a_reset_before_its_time_is_reported() {
        let mut all = Readings::default();
        all.put(Service::Codex, "a", reading(NOW, 70., NOW + 90_000));
        all.put(Service::Codex, "a", reading(NOW + 60, 72., NOW + 90_000));
        assert_eq!(all.get(Service::Codex, "a").unwrap().early_reset, None);
        all.put(Service::Codex, "a", reading(NOW + 120, 0., NOW + 700_000));
        assert_eq!(
            all.get(Service::Codex, "a").unwrap().early_reset,
            Some(NOW + 120)
        );
        // Used again before it was read: the new week tells when it began.
        all.put(Service::Codex, "c", reading(NOW, 70., NOW + 90_000));
        let late = reading(NOW + 9000, 8., NOW + 300 + WEEK);
        all.put(Service::Codex, "c", late);
        let early = |id| all.get(Service::Codex, id).unwrap().early_reset;
        assert_eq!(early("c"), Some(NOW + 300));
        assert_eq!(all.last_early_reset(Service::Codex), Some(NOW + 300));

        all.put(Service::Codex, "b", reading(NOW, 70., NOW + 100));
        all.put(Service::Codex, "b", reading(NOW + 200, 0., NOW + 700_000));
        assert_eq!(all.get(Service::Codex, "b").unwrap().early_reset, None);
        assert!(all.signs_of_reset(Service::Codex).contains(&(NOW + 120)));
        assert!(all.signs_of_reset(Service::Claude).is_empty());
    }

    #[test]
    fn a_larger_limit_or_a_saved_reset_is_no_early_reset() {
        let before = reading(NOW, 60., NOW + 90_000);
        assert!(!reading(NOW + 60, 30., NOW + 90_000).began_early(&before));
        let month = quota(NOW + 60, &[(TIER_THIRTY_DAY, 1., NOW + 900_000)]);
        assert!(!Reading::from_quota(&month).unwrap().began_early(&before));
        let after = reading(NOW + 60, 0., NOW + 700_000);
        assert!(after.began_early(&before));
        let credits = |reading: &Reading, n| Reading {
            credits: Some(n),
            ..reading.clone()
        };
        assert!(!credits(&after, 1).began_early(&credits(&before, 2)));
        assert!(credits(&after, 2).began_early(&credits(&before, 2)));
    }

    /// As on 29 December 2026: every week began right after the reset.
    #[test]
    fn weeks_that_all_began_anew_speak_for_a_reset() {
        let mut all = Readings::default();
        let service = Service::Codex;
        all.put(service, "a", reading(NOW, 16., NOW - 7200 + WEEK));
        assert!(all.signs_of_reset(service).is_empty());
        all.put(service, "b", reading(NOW, 31., NOW - 3600 + WEEK));
        assert_eq!(all.signs_of_reset(service), [NOW - 7200]);
        // Unused: its end only moves along.
        all.put(service, "c", reading(NOW, 0., NOW + WEEK));
        assert_eq!(all.signs_of_reset(service), [NOW - 7200]);
        // A week from before stands against it.
        all.put(service, "d", reading(NOW, 50., NOW + 9000));
        assert_eq!(all.signs_of_reset(service), [NOW + 9000 - WEEK]);
        let month = quota(NOW, &[(TIER_THIRTY_DAY, 16., NOW + 9000)]);
        assert_eq!(Reading::from_quota(&month).unwrap().began, None);
    }

    #[test]
    fn old_readings_give_no_advice_except_for_antigravity() {
        let mut all = Readings::default();
        for service in Service::ALL {
            all.put(service, "a", reading(NOW, 70., NOW + 90_000));
        }
        let later = NOW + 4 * 3600;
        assert!(all.candidate(Service::Codex, "a", NOW + 3600).is_some());
        assert!(all.candidate(Service::Codex, "a", later).is_none());
        assert!(all.candidate(Service::Agy, "a", later).is_some());
    }

    #[test]
    fn survives_saving_and_forgets_removed_accounts() {
        let mut all = Readings::default();
        all.put(Service::Claude, "a", reading(NOW, 70., NOW + 90_000));
        all.put(Service::Claude, "b", reading(NOW, 70., NOW + 90_000));
        let text = serde_json::to_string(&all).unwrap();
        let mut back: Readings = serde_json::from_str(&text).unwrap();
        assert_eq!(back, all);
        assert!(back.keep(Service::Claude, &["a"], NOW));
        assert!(back.get(Service::Claude, "b").is_none());
        assert!(!back.keep(Service::Claude, &["a"], NOW));
        // Read while the clock was a day ahead.
        assert!(back.keep(Service::Claude, &["a"], NOW - DAY));
    }
}
