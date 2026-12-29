//! "Use now": which account of one service to work with next.
//!
//! 1. Stay with the account in use while it has enough left for a task.
//! 2. Then take the one that loses the most by waiting: what is left of its week, spread over
//!    the time until the week ends. A week that has not started yet has all its time left.
//! 3. When none has enough for a task, take the one with the most left.
//! 4. When all are used up, name the one that is back first.
//!
//! Compared in a simulation with 2 to 7 accounts, with and without frequent resets. Taking the
//! week that ends first left up to 2 points more of the work undone with 7 accounts, for as
//! many switches. Leaving an account early for one whose week is about to end gained nothing
//! that was worth the switches.

use serde::{Deserialize, Serialize};

use super::DAY;

/// Enough for a task, in percent of a short window.
const TASK: f64 = 15.;
/// With less than this left, an account counts as used up.
const USEFUL: f64 = 1.;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    /// Percent left.
    pub left: f64,
    /// Unix seconds. Unknown while the window has not started.
    #[serde(alias = "resets_at", skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
}

impl Window {
    /// The window as it is now: one whose end has passed is full again.
    pub fn at(self, now: i64) -> Self {
        match self.resets_at {
            Some(end) if end <= now => Self {
                left: 100.,
                resets_at: None,
            },
            _ => self,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub id: String,
    pub short: Option<Window>,
    pub long: Option<Window>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "backAt")]
pub enum Action {
    /// It is in use already and has enough left.
    Keep,
    Use,
    /// Every account is used up. This one is back first, at the given time.
    Wait(i64),
}

impl Candidate {
    /// What can be used in one go, in percent of a short window. None when used up.
    ///
    /// `short_in_long`: how much of the long window one full short window takes.
    fn ready(&self, short_in_long: f64, now: i64) -> Option<f64> {
        let short = self.short.map(|w| w.at(now).left);
        let long = self.long.map(|w| w.at(now).left);
        if short.or(long).is_none() || short.into_iter().chain(long).any(|left| left < USEFUL) {
            return None;
        }
        let from_long = long.map_or(100., |left| left / short_in_long);
        Some(from_long.min(short.unwrap_or(100.)).min(100.))
    }

    /// How fast the long window is lost while the account is not used, in percent per second.
    fn loss(&self, now: i64) -> f64 {
        self.long.map_or(0., |window| {
            let window = window.at(now);
            let time = window.resets_at.map_or(7 * DAY, |end| end - now);
            window.left / time as f64
        })
    }

    /// When a used up account can work again.
    fn back_at(&self, now: i64) -> Option<i64> {
        let mut back = None;
        for window in [self.short, self.long].into_iter().flatten() {
            let window = window.at(now);
            if window.left < USEFUL {
                back = back.max(Some(window.resets_at?));
            }
        }
        back
    }
}

/// `current`: the account in use. `named`: the one named last time, so the advice does not
/// jump while the user has not followed it yet.
pub fn best<'a>(
    all: &'a [Candidate],
    current: Option<&str>,
    named: Option<&str>,
    short_in_long: f64,
    now: i64,
) -> Option<(&'a str, Action)> {
    let ready: Vec<(&Candidate, f64)> = all
        .iter()
        .filter_map(|c| Some((c, c.ready(short_in_long, now)?)))
        .collect();
    let Some(most) = ready.iter().map(|(_, left)| *left).max_by(f64::total_cmp) else {
        return all
            .iter()
            .filter_map(|c| Some((c.back_at(now)?, c.id.as_str())))
            .min()
            .map(|(at, id)| (id, Action::Wait(at)));
    };
    // Below a task's worth, moving on only pays off for at least twice as much.
    let enough = TASK.min(most / 2.);
    let stays = [current, named]
        .into_iter()
        .flatten()
        .find_map(|id| ready.iter().find(|(c, left)| c.id == id && *left >= enough));
    let first = || {
        ready
            .iter()
            .filter(|(_, left)| *left >= TASK.min(most))
            .min_by(|(a, x), (b, y)| {
                b.loss(now)
                    .total_cmp(&a.loss(now))
                    .then(y.total_cmp(x))
                    .then_with(|| a.id.cmp(&b.id))
            })
    };
    let id = stays.or_else(first)?.0.id.as_str();
    let action = if Some(id) == current {
        Action::Keep
    } else {
        Action::Use
    };
    Some((id, action))
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_800_000_000;
    const HOUR: i64 = 3600;

    fn window((left, hours): (f64, i64)) -> Window {
        Window {
            left,
            // 0: not started
            resets_at: (hours != 0).then_some(NOW + hours * HOUR),
        }
    }
    fn account(id: &str, short: (f64, i64), long: (f64, i64)) -> Candidate {
        Candidate {
            id: id.into(),
            short: Some(window(short)),
            long: Some(window(long)),
        }
    }
    fn pick<'a>(
        all: &'a [Candidate],
        current: Option<&str>,
        named: Option<&str>,
    ) -> Option<(&'a str, Action)> {
        best(all, current, named, 0.16, NOW)
    }

    #[test]
    fn stays_while_there_is_enough_for_a_task() {
        let mut all = [
            account("current", (80., 4), (97., 167)),
            account("full", (100., 0), (100., 0)),
            account("ends-soon", (100., 0), (60., 31)),
        ];
        let current = Some("current");
        assert_eq!(pick(&all, current, None), Some(("current", Action::Keep)));
        assert_eq!(
            pick(&all, current, Some("full")),
            Some(("current", Action::Keep))
        );
        all[0] = account("current", (14., 2), (90., 160));
        assert_eq!(pick(&all, current, None), Some(("ends-soon", Action::Use)));
        // The week can be the tighter limit: 2% of it is an eighth of a short window.
        all[0] = account("current", (100., 0), (2., 160));
        assert_eq!(pick(&all, current, None), Some(("ends-soon", Action::Use)));
    }

    #[test]
    fn the_week_that_loses_the_most_by_waiting_goes_first() {
        let all = [
            account("little-left", (100., 0), (10., 48)),
            account("unstarted", (100., 0), (100., 0)),
            account("later", (95., 1), (95., 144)),
            account("soon", (40., 3), (60., 31)),
        ];
        assert_eq!(pick(&all, None, None), Some(("soon", Action::Use)));
        assert_eq!(pick(&all[..3], None, None), Some(("later", Action::Use)));
        // Its remainder is lost more slowly than a week that could already be running.
        let rest = pick(&all[..2], None, None);
        assert_eq!(rest, Some(("unstarted", Action::Use)));
    }

    #[test]
    fn the_named_account_stays_until_the_advice_is_followed() {
        let all = [
            account("used-up", (0., 3), (50., 100)),
            account("a", (90., 4), (60., 100)),
            account("b", (92., 4), (61., 90)),
        ];
        let current = Some("used-up");
        assert_eq!(pick(&all, current, None), Some(("b", Action::Use)));
        assert_eq!(pick(&all, current, Some("a")), Some(("a", Action::Use)));
        assert_eq!(pick(&all, Some("a"), Some("b")), Some(("a", Action::Keep)));
    }

    #[test]
    fn a_used_up_window_rules_an_account_out() {
        let all = [
            account("short", (0., 2), (80., 10)),
            account("week", (100., 0), (0., 10)),
            account("free", (50., 2), (30., 160)),
        ];
        assert_eq!(pick(&all, Some("short"), None), Some(("free", Action::Use)));
    }

    #[test]
    fn a_window_that_has_ended_counts_as_full() {
        let all = [
            account("ended", (0., -1), (60., 20)),
            account("other", (90., 4), (60., 160)),
        ];
        assert_eq!(pick(&all, None, None), Some(("ended", Action::Use)));
    }

    #[test]
    fn with_little_left_everywhere_only_a_clear_gain_is_worth_a_switch() {
        let mut all = [
            account("current", (6., 2), (50., 9)),
            account("more", (10., 2), (50., 90)),
        ];
        let current = Some("current");
        assert_eq!(pick(&all, current, None), Some(("current", Action::Keep)));
        all[0] = account("current", (4., 2), (50., 9));
        assert_eq!(pick(&all, current, None), Some(("more", Action::Use)));
    }

    #[test]
    fn when_all_are_used_up_the_first_one_back_is_named() {
        let all = [
            account("short", (0., 3), (50., 90)),
            account("both", (0., 1), (0., 40)),
        ];
        let back = Action::Wait(NOW + 3 * HOUR);
        assert_eq!(pick(&all, Some("both"), None), Some(("short", back)));
    }

    #[test]
    fn one_window_is_enough_and_none_gives_no_advice() {
        let only = |short, long| Candidate {
            id: "a".into(),
            short,
            long,
        };
        let weekly = [only(None, Some(window((70., 12))))];
        assert_eq!(pick(&weekly, None, None), Some(("a", Action::Use)));
        assert_eq!(pick(&[only(None, None)], None, None), None);
        assert_eq!(pick(&[], None, None), None);
    }
}
