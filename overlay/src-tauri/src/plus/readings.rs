//! The last limits of every account, kept across restarts in `plus.json`.
//! The file holds account ids, percentages and times. No names and no sign-ins.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::choose::{Candidate, Window};
use crate::services::subscription::{
    SubscriptionQuota, TIER_FIVE_HOUR, TIER_MONTHLY, TIER_SEVEN_DAY, TIER_THIRTY_DAY,
};
use crate::services::subscription_agy::{TIER_AGY_GEMINI_FIVE_HOUR, TIER_AGY_GEMINI_WEEKLY};

const DAY: i64 = 86_400;
/// A reading older than this is not used for advice: the account may have been used elsewhere.
const USABLE: i64 = 3 * 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    Codex,
    Claude,
    Agy,
}

impl Service {
    pub const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::Agy];

    /// How much of the weekly limit one full five-hour window takes.
    pub fn short_in_long(self) -> f64 {
        match self {
            Self::Claude => 0.12,
            _ => 0.18,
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

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    left: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resets_at: Option<i64>,
    span: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    short: Option<Saved>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    long: Option<Saved>,
    /// When the long limit was last seen full again before its announced end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub early_reset: Option<i64>,
}

impl Reading {
    pub fn from_quota(quota: &SubscriptionQuota) -> Option<Self> {
        if !quota.success {
            return None;
        }
        let window = |names: &[(&str, i64)]| {
            names.iter().find_map(|(name, span)| {
                let tier = quota.tiers.iter().find(|t| t.name == *name)?;
                let left = 100. - tier.utilization;
                left.is_finite().then(|| Saved {
                    left: left.clamp(0., 100.),
                    resets_at: tier.resets_at.as_deref().and_then(unix),
                    span: *span,
                })
            })
        };
        let reading = Self {
            at: quota.queried_at? / 1000,
            short: window(&[
                (TIER_FIVE_HOUR, 5 * 3600),
                (TIER_AGY_GEMINI_FIVE_HOUR, 5 * 3600),
            ]),
            long: window(&[
                (TIER_SEVEN_DAY, 7 * DAY),
                (TIER_AGY_GEMINI_WEEKLY, 7 * DAY),
                (TIER_THIRTY_DAY, 30 * DAY),
                (TIER_MONTHLY, 30 * DAY),
            ]),
            early_reset: None,
        };
        (reading.short.is_some() || reading.long.is_some()).then_some(reading)
    }
}

fn unix(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|t| t.timestamp())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Readings(BTreeMap<Service, BTreeMap<String, Reading>>);

impl Readings {
    pub fn get(&self, service: Service, id: &str) -> Option<&Reading> {
        self.0.get(&service)?.get(id)
    }

    /// Takes a reading over if it is newer. Returns whether anything changed.
    pub fn put(&mut self, service: Service, id: &str, mut new: Reading) -> bool {
        let accounts = self.0.entry(service).or_default();
        if let Some(old) = accounts.get(id) {
            if new.at <= old.at {
                return false;
            }
            new.early_reset = match (old.long, new.long) {
                (Some(before), Some(after))
                    if before.resets_at.is_some_and(|end| end > new.at + 3600)
                        && after.left >= before.left + 10. =>
                {
                    Some(new.at)
                }
                _ => old.early_reset,
            };
        }
        accounts.insert(id.to_string(), new);
        true
    }

    /// Drops accounts that are no longer signed in.
    pub fn keep(&mut self, service: Service, ids: &[String]) -> bool {
        let Some(accounts) = self.0.get_mut(&service) else {
            return false;
        };
        let before = accounts.len();
        accounts.retain(|id, _| ids.contains(id));
        accounts.len() != before
    }

    pub fn candidate(&self, service: Service, id: &str, now: i64) -> Option<Candidate> {
        let reading = self.get(service, id)?;
        // Antigravity only reports the account in use. The others keep their last reading.
        if service != Service::Agy && now - reading.at > USABLE {
            return None;
        }
        let window = |saved: Saved| Window {
            left: saved.left,
            resets_at: saved.resets_at,
            span: saved.span,
        };
        Some(Candidate {
            id: id.to_string(),
            short: reading.short.map(window),
            long: reading.long.map(window),
        })
    }

    /// Percent left and end of the long limit, as it is now.
    pub fn long(&self, service: Service, id: &str, now: i64) -> Option<(f64, Option<i64>)> {
        let window = self.candidate(service, id, now)?.long?.at(now);
        Some((window.left, window.resets_at))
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
        assert_eq!(all.long(Service::Codex, "a", NOW).unwrap().0, 60.);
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

        all.put(Service::Codex, "b", reading(NOW, 70., NOW + 100));
        all.put(Service::Codex, "b", reading(NOW + 200, 0., NOW + 700_000));
        assert_eq!(all.get(Service::Codex, "b").unwrap().early_reset, None);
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
        assert!(back.keep(Service::Claude, &["a".into()]));
        assert!(back.get(Service::Claude, "b").is_none());
    }
}
