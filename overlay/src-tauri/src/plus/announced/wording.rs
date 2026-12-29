//! Times and amounts out of the wording of a post. Nothing is guessed: what is not written
//! out is not known.

use std::sync::LazyLock;

use chrono::{DateTime, Datelike, Days, Duration, NaiveDate, NaiveDateTime, NaiveTime, Weekday};
use regex::{Captures, Regex};

use crate::plus::{DAY, HOUR};

macro_rules! pattern {
    ($name:ident, $($part:expr),+) => {
        static $name: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(concat!("(?i)", $($part),+)).unwrap());
    };
}

pattern!(
    CLOCK,
    r"\b(1[0-2]|[1-9])(?::([0-5]\d))? ?([ap])m \(?(P[SD]?T|UTC|GMT)\b"
);
pattern!(
    DATE,
    r"\b(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec)",
    r"(?:uary|ruary|ch|il|e|y|ust|t|tember|ober|ember)?\.? ",
    r"(\d\d?)(?:st|nd|rd|th)?\b(?:,? (20\d\d))?"
);
pattern!(
    NEXT_HOURS,
    r"\b(?:within|in) the next (?:(\d\d?) )?hours?\b"
);
pattern!(DAY_ENDS, r"\b(?:by|before) (?:EOD|midnight P[SD]?T)\b");
pattern!(TODAY, r"\b(?:today|tonight)\b");
pattern!(TOMORROW, r"\btomorrow\b");
pattern!(WEEKDAY, r"\b(?:mon|tues|wednes|thurs|fri|satur|sun)day\b");
pattern!(RESET, r"\bresets?\b");
// The time in such a sentence is not the one a reset is planned for.
pattern!(
    OTHER,
    r"\b(?:yesterday|last night|ago|until|through|expires?|use (?:it|them) by)\b"
);
// Plans are called "Max 5x" and "Max 20x".
pattern!(
    PLAN,
    r"\bMax \(?\d+x\)?(?:(?:/|, and |, | and | or )(?:Max )?\d+x)*"
);
pattern!(AMOUNT, r"\b(up to )?(\d+(?:\.\d+)?)(x\b|%)");
pattern!(LESS, r"\b(?:lower|less|fewer|reduced|cut)\b");
pattern!(UNTIL, r"\b(?:until|through) ");

fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive(['.', '!', '?', '\n'])
}

/// The time a post names for a reset. None unless it is written out.
pub fn due(text: &str, posted: i64) -> Option<i64> {
    let text: String = sentences(text).filter(|s| !OTHER.is_match(s)).collect();
    if let Some(hours) = NEXT_HOURS.captures(&text) {
        let hours = hours.get(1).map_or(Ok(1), |n| n.as_str().parse::<i64>());
        return Some(posted + hours.ok()? * HOUR);
    }
    let clock = CLOCK.captures(&text);
    let utc = clock
        .as_ref()
        .is_some_and(|c| !c[4].to_ascii_uppercase().starts_with('P'));
    let local = if utc {
        DateTime::from_timestamp(posted, 0)?.naive_utc()
    } else {
        pacific(posted)?
    };
    let today = local.date();
    let day = if let Some(date) = DATE.captures(&text) {
        day(&date, today)?
    } else if TOMORROW.is_match(&text) {
        today + Days::new(1)
    } else if let Some(name) = WEEKDAY.find(&text).filter(|_| !TODAY.is_match(&text)) {
        let wanted: Weekday = name.as_str().parse().ok()?;
        today + Days::new(wanted.days_since(today.weekday()).into())
    } else {
        today
    };
    let due = match clock {
        Some(clock) => day.and_time(time(&clock)?),
        None if DAY_ENDS.is_match(&text) => (day + Days::new(1)).into(),
        None => return None,
    };
    let due = if utc {
        due.and_utc().timestamp()
    } else {
        from_pacific(due)?
    };
    // A time that had passed already is about a reset that is done, also when its date only
    // comes again next year.
    (due > posted && due < posted + 30 * DAY).then_some(due)
}

/// Whether a reset is announced for the next day.
pub fn tomorrow(text: &str) -> bool {
    sentences(text).any(|s| TOMORROW.is_match(s) && RESET.is_match(s))
}

/// How much more usage a post about the limits names, and until when. None unless it has both.
pub fn more(text: &str, posted: i64) -> Option<(String, i64)> {
    let named = PLAN.replace_all(text, "Max");
    let amount = AMOUNT.captures(&named).filter(|_| !LESS.is_match(text))?;
    let label = match (&amount[3], amount.get(1)) {
        ("%", _) => format!("{}% more", &amount[2]),
        (_, Some(_)) => format!("Up to {}x", &amount[2]),
        _ => format!("{}x", &amount[2]),
    };
    let rest = &text[UNTIL.find(text)?.end()..];
    let date = DATE
        .captures(rest)
        .filter(|d| d.get(0).unwrap().start() == 0)?;
    let day = day(&date, pacific(posted)?.date())?;
    // Without a time the whole day counts.
    let after = sentences(&rest[date.get(0)?.end()..]).next().unwrap_or("");
    let clock = CLOCK.captures(after);
    // Directly after the date: " at 4pm PT". Further on it belongs to something else.
    let end = match clock.filter(|c| c.get(0).unwrap().start() <= ", at ".len()) {
        Some(clock) => day.and_time(time(&clock)?),
        None => (day + Days::new(1)).into(),
    };
    let end = from_pacific(end)?;
    (end > posted).then_some((label, end))
}

/// The day a date names. Without a year it is the next one, seen from `today`.
fn day(date: &Captures, today: NaiveDate) -> Option<NaiveDate> {
    let month: chrono::Month = date[1].parse().ok()?;
    let of = |year| NaiveDate::from_ymd_opt(year, month.number_from_month(), date[2].parse().ok()?);
    match date.get(3) {
        Some(year) => of(year.as_str().parse().ok()?),
        None => of(today.year())
            .filter(|day| *day >= today)
            .or_else(|| of(today.year() + 1)),
    }
}

fn time(clock: &Captures) -> Option<NaiveTime> {
    let hour = clock[1].parse::<u32>().ok()? % 12;
    let half = if clock[3].eq_ignore_ascii_case("p") {
        12
    } else {
        0
    };
    let minute = clock.get(2).map_or(Ok(0), |m| m.as_str().parse()).ok()?;
    NaiveTime::from_hms_opt(hour + half, minute, 0)
}

/// The time on a clock at the Pacific coast. Daylight saving runs from the second Sunday of
/// March to the first of November. Posts say "PST" all year and mean the time on the clock.
fn from_pacific(local: NaiveDateTime) -> Option<i64> {
    let change = |month, nth| {
        NaiveDate::from_weekday_of_month_opt(local.year(), month, Weekday::Sun, nth)?
            .and_hms_opt(2, 0, 0)
    };
    let summer = change(3, 2)? <= local && local < change(11, 1)?;
    Some(local.and_utc().timestamp() + if summer { 7 } else { 8 } * HOUR)
}

fn pacific(at: i64) -> Option<NaiveDateTime> {
    let utc = DateTime::from_timestamp(at, 0)?.naive_utc();
    let summer = utc - Duration::hours(7);
    if from_pacific(summer) == Some(at) {
        Some(summer)
    } else {
        Some(utc - Duration::hours(8))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::at;
    use super::*;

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
                "2026-12-25T22:49",
                "Mostly propagated. Second reset landing tomorrow by 4pm PST.",
                "2026-12-27T00:00",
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
            (
                "2026-07-21T16:47",
                "New day, new usage reset. Lands in the next hour.",
                "2026-07-21T17:47",
            ),
            ("2026-10-25T03:40", "By midnight PST", "2026-10-25T07:00"),
            (
                "2026-10-10T22:16",
                "Global reset by EOD.",
                "2026-10-11T07:00",
            ),
            (
                "2026-12-02T04:44",
                "All done. Tomorrow, we reset again. It will be by by EOD.",
                "2026-12-03T08:00",
            ),
            (
                "2026-12-01T20:00",
                "Reset on Friday, 9:30 am PT",
                "2026-12-04T17:30",
            ),
            ("2026-12-01T20:00", "Reset at 11 pm UTC", "2026-12-01T23:00"),
            // Only the sentence about the reset counts.
            (
                "2026-12-21T20:00",
                "After Friday's outage, reset by 4pm PT today",
                "2026-12-22T00:00",
            ),
            (
                "2026-12-21T20:00",
                "2x usage until January 3 at 4pm PT. Also a reset by 3pm PT.",
                "2026-12-21T23:00",
            ),
            (
                "2026-12-21T20:00",
                "Reset on January 3 at 4pm PT",
                "2027-01-04T00:00",
            ),
            (
                "2026-12-28T20:00",
                "Reset on December 31st by 4pm PT",
                "2027-01-01T00:00",
            ),
            (
                "2026-12-28T20:00",
                "Reset Dec. 31, 4pm PT",
                "2027-01-01T00:00",
            ),
            (
                "2026-12-28T20:00",
                "Reset of the separate 5-hour limits by 4pm PT",
                "2026-12-29T00:00",
            ),
            // The clocks change that night.
            (
                "2027-03-13T20:00",
                "Reset tomorrow by 10am PT",
                "2027-03-14T17:00",
            ),
            (
                "2026-10-31T20:00",
                "Reset tomorrow by 10am PT",
                "2026-11-01T18:00",
            ),
        ] {
            assert_eq!(due(text, at(posted)), Some(at(meant)), "{text}");
        }
    }

    #[test]
    fn guesses_no_time() {
        let posted = at("2026-12-28T17:04");
        for text in [
            "",
            "At 8am PST today, something was pressed.",
            "Last night around 2am to 4am we had an outage. We reset.",
            "We reset last night at 11pm PT",
            "Reset for all, and up to 2x usage until January 3 at 4pm PT",
            "Use it by December 28 at 11:59pm PT",
            "We reset limits for everyone after the December 26 incident at 2pm PT.",
            "Reset in the next few hours",
            "Back to 100%",
            "Tomorrow we reset again",
        ] {
            assert_eq!(due(text, posted), None, "{text}");
        }
    }

    #[test]
    fn tells_a_reset_tomorrow_from_a_good_night() {
        assert!(tomorrow("All done. Tomorrow, we reset again."));
        assert!(!tomorrow(
            "Reset is through. See you tomorrow for good news."
        ));
        assert!(!tomorrow(
            "It is all propagated. Enjoy some mad codexing tomorrow."
        ));
    }

    #[test]
    fn the_clock_changes_twice_a_year() {
        for time in [
            "2026-03-08T09:59",
            "2026-03-08T10:00",
            "2026-07-01T00:00",
            "2026-11-01T07:59",
            "2026-11-01T10:00",
            "2026-12-31T23:59",
        ] {
            assert_eq!(
                from_pacific(pacific(at(time)).unwrap()),
                Some(at(time)),
                "{time}"
            );
        }
    }

    /// Wording of the list, as used since May 2026.
    #[test]
    fn reads_how_much_more_usage_there_is_and_until_when() {
        let posted = at("2026-12-21T19:52");
        for (text, meant) in [
            (
                "Raised usage up to 2x for the holidays on eligible plans until January 3 at 4pm PT, for accounts created before December 21 at 10am PT.",
                Some(("Up to 2x", "2027-01-04T00:00")),
            ),
            (
                "Raised weekly limits 50% through July 13 for Pro, on top of the doubled 5-hour limits.",
                Some(("50% more", "2027-07-14T07:00")),
            ),
            ("2x until January 3, for accounts created before December 21 at 10am PT.", Some(("2x", "2027-01-04T08:00"))),
            (
                "Raised limits for Max 5x and 20x plans by 50% until January 3 at 4pm PT",
                Some(("50% more", "2027-01-04T00:00")),
            ),
            ("2x limits until Dec 31, 2026", Some(("2x", "2027-01-01T08:00"))),
            ("Said weekly limits rise a permanent 25% from Sept 14, with the temporary 50% increase holding until then.", None),
            ("Doubled 5-hour limits on Pro.", None),
            ("Reduced limits by 20% until January 3 at 4pm PT.", None),
            ("Something new until January 3 at 4pm PT.", None),
        ] {
            let meant = meant.map(|(label, end)| (label.to_string(), at(end)));
            assert_eq!(more(text, posted), meant, "{text}");
        }
    }
}
