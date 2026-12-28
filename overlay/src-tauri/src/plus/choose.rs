//! "Use now": which account of one service to work with next.
//!
//! The order has no scores to tune:
//! 1. an account needs something left in every window,
//! 2. enough for a block of work goes before enough for a short task,
//! 3. among those, the weekly quota that would expire unused first, in coarse steps,
//! 4. more left right now, then the id, so equal accounts never flicker.
//!
//! The short window only says whether an account can be used now. It never makes
//! an account urgent, because a new one starts with the next message anyway.

/// A block of work: a good part of one short window, in percent.
const BLOCK: f64 = 40.;
const TASK: f64 = 15.;
/// Accounts whose urgency differs by less than about this factor count as equal.
const STEP: f64 = 4.;
/// With less than this left, switching to the account is not worth it.
const USEFUL: f64 = 1.;
/// The account named last time stays until another one is better by this share.
const KEEP: f64 = 0.8;
const HOUR: i64 = 3600;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    /// Percent left.
    pub left: f64,
    /// Unix seconds.
    pub resets_at: Option<i64>,
    /// Length in seconds.
    pub span: i64,
}

impl Window {
    /// The window as it is now: one whose end has passed is full again.
    pub fn at(self, now: i64) -> Self {
        match self.resets_at {
            Some(end) if end <= now => Self {
                left: 100.,
                resets_at: None,
                ..self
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

#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    /// Work with this account.
    Now(String),
    /// Every account is used up. This one comes back first, at the given time.
    Wait(String, i64),
}

#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct Rank {
    tier: u8,
    urgency: f64,
    run: f64,
    /// Percent of the long window per hour that must be used to waste nothing.
    pace: f64,
}

/// `short_in_long`: how much of the long window one full short window takes.
fn rank(c: &Candidate, short_in_long: f64, now: i64) -> Option<Rank> {
    let short = c.short.map(|w| w.at(now));
    let long = c.long.map(|w| w.at(now)).or(short)?;
    if long.left < USEFUL || short.is_some_and(|w| w.left < USEFUL) {
        return None;
    }
    let run = (long.left / short_in_long)
        .min(100.)
        .min(short.map_or(100., |w| w.left));
    let tier = match run {
        r if r >= BLOCK => 2,
        r if r >= TASK => 1,
        _ => 0,
    };
    let ends_in = long.resets_at.map_or(long.span, |end| end - now).max(HOUR);
    let pace = if tier == 2 {
        long.left / (ends_in as f64 / HOUR as f64)
    } else {
        0.
    };
    let urgency = if tier == 2 {
        pace.max(1e-6).log(STEP).floor()
    } else {
        0.
    };
    Some(Rank {
        tier,
        urgency,
        run,
        pace,
    })
}

/// When an account that is used up can work again.
fn back_at(c: &Candidate, now: i64) -> Option<i64> {
    let mut back = None;
    for window in [c.short, c.long].into_iter().flatten().map(|w| w.at(now)) {
        if window.left < USEFUL {
            back = back.max(Some(window.resets_at?));
        }
    }
    back
}

pub fn best(all: &[Candidate], held: Option<&str>, short_in_long: f64, now: i64) -> Option<Choice> {
    let mut ranked: Vec<(Rank, &str)> = all
        .iter()
        .filter_map(|c| Some((rank(c, short_in_long, now)?, c.id.as_str())))
        .collect();
    ranked.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(b.1))
    });
    let Some(&(top, first)) = ranked.first() else {
        return all
            .iter()
            .filter_map(|c| Some((back_at(c, now)?, c.id.as_str())))
            .min()
            .map(|(at, id)| Choice::Wait(id.to_string(), at));
    };
    let keeps = |r: &Rank| {
        r.tier == top.tier
            && if r.tier == 2 {
                r.urgency == top.urgency || r.pace >= top.pace * KEEP
            } else {
                r.run >= top.run * KEEP
            }
    };
    let id = ranked
        .iter()
        .find(|(r, id)| Some(*id) == held && keeps(r))
        .map_or(first, |(_, id)| id);
    Some(Choice::Now(id.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_800_000_000;
    const RATIO: f64 = 0.18;

    fn account(id: &str, short: Option<(f64, i64)>, long: Option<(f64, i64)>) -> Candidate {
        let window = |span: i64| {
            move |(left, hours): (f64, i64)| Window {
                left,
                resets_at: Some(NOW + hours * HOUR),
                span,
            }
        };
        Candidate {
            id: id.into(),
            short: short.map(window(5 * HOUR)),
            long: long.map(window(168 * HOUR)),
        }
    }
    fn pick(all: &[Candidate], held: Option<&str>) -> Option<Choice> {
        best(all, held, RATIO, NOW)
    }
    fn now(id: &str) -> Option<Choice> {
        Some(Choice::Now(id.into()))
    }

    #[test]
    fn the_week_that_expires_first_wins_over_a_started_short_window() {
        let all = [
            account("later", Some((95., 1)), Some((95., 144))),
            account("soon", Some((100., 5)), Some((60., 31))),
        ];
        assert_eq!(pick(&all, None), now("soon"));
    }

    #[test]
    fn an_account_without_a_short_window_can_win() {
        let all = [
            account("both", Some((80., 3)), Some((90., 150))),
            account("weekly", None, Some((70., 12))),
        ];
        assert_eq!(pick(&all, None), now("weekly"));
    }

    #[test]
    fn a_used_up_window_rules_an_account_out() {
        let all = [
            account("short", Some((0., 2)), Some((80., 10))),
            account("week", Some((100., 5)), Some((0., 10))),
            account("free", Some((50., 2)), Some((30., 160))),
        ];
        assert_eq!(pick(&all, None), now("free"));
    }

    #[test]
    fn a_window_that_has_ended_counts_as_full() {
        let all = [
            account("ended", Some((0., -1)), Some((60., 20))),
            account("other", Some((90., 4)), Some((60., 160))),
        ];
        assert_eq!(pick(&all, None), now("ended"));
    }

    #[test]
    fn enough_for_a_block_goes_before_an_urgent_rest() {
        let all = [
            account("rest", Some((10., 1)), Some((90., 5))),
            account("block", Some((100., 5)), Some((90., 160))),
        ];
        assert_eq!(pick(&all, None), now("block"));
    }

    #[test]
    fn the_named_account_stays_until_another_is_clearly_better() {
        let all = [
            account("a", Some((90., 4)), Some((60., 100))),
            account("b", Some((92., 4)), Some((61., 100))),
        ];
        assert_eq!(pick(&all, None), now("b"));
        assert_eq!(pick(&all, Some("a")), now("a"));
        let changed = [
            account("a", Some((5., 4)), Some((60., 100))),
            all[1].clone(),
        ];
        assert_eq!(pick(&changed, Some("a")), now("b"));
    }

    #[test]
    fn when_all_are_used_up_the_first_one_back_is_named() {
        let all = [
            account("short", Some((0., 3)), Some((50., 90))),
            account("both", Some((0., 1)), Some((0., 40))),
        ];
        assert_eq!(
            pick(&all, None),
            Some(Choice::Wait("short".into(), NOW + 3 * HOUR))
        );
    }

    #[test]
    fn no_data_gives_no_advice() {
        assert_eq!(pick(&[], None), None);
        assert_eq!(pick(&[account("a", None, None)], None), None);
    }
}
