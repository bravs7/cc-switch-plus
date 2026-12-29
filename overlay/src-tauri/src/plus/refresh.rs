//! Reads the limits of all accounts in the background, one account at a time.

use std::time::Duration;

use tauri::{AppHandle, Manager};

use super::accounts::{self, of, Account, Cards};
use super::readings::Service;
use super::{absorb, announced, now, with, Plus};

/// Time between two reads of an account. The one in use changes faster.
const IN_USE: i64 = 10 * 60;
const OTHERS: i64 = 30 * 60;
const RETRY: i64 = 5 * 60;
/// Pause between two accounts, so they are never asked all at once.
const GAP: Duration = Duration::from_secs(6);
const IDLE: Duration = Duration::from_secs(60);
const FIRST: Duration = Duration::from_secs(45);

/// The account whose limits are due, the one read longest ago first, and how often it is read.
/// After an announced reset every account is due once, so its new limits show up at once.
/// Antigravity is left to the app: only the account in use can be read, and that starts its
/// command-line tool.
fn due<'a>(
    plus: &Plus,
    accounts: &'a [Account],
    cards: &Cards,
    now: i64,
) -> Option<(&'a Account, i64)> {
    accounts
        .iter()
        .filter(|a| a.service != Service::Agy)
        // One account needs no advice, and its own card already reads it.
        .filter(|a| of(accounts, a.service).nth(1).is_some())
        .filter_map(|a| {
            let in_use = cards.current(a.service) == Some(a.id.as_str());
            let every = if in_use { IN_USE } else { OTHERS };
            let read = plus.readings.get(a.service, &a.id).map_or(0, |r| r.at);
            let asked = plus.asked.get(&(a.service, a.id.clone())).copied();
            let (asked, pause) = asked.unwrap_or_default();
            let reset = announced::landed(&plus.posts, a.service, now).unwrap_or(0);
            let due = now >= (read + every).max(asked + pause) || read.max(asked) < reset;
            due.then_some((a, every, read))
        })
        .min_by_key(|(_, _, read)| *read)
        .map(|(a, every, _)| (a, every))
}

/// Reads one due account. Returns whether there was one.
async fn one(app: &AppHandle) -> bool {
    // "Query quota automatically" is off: nothing is asked without a click.
    if crate::settings::get_settings().official_quota_manual_only {
        return false;
    }
    let accounts = accounts::list(app).await;
    absorb(app, &accounts).await;
    let cards = Cards::load(app).await;
    let now = now();
    let Some((account, every)) =
        with(|plus| due(plus, &accounts, &cards, now).map(|(a, every)| (a.clone(), every)))
    else {
        return false;
    };
    let id = account.id.clone();
    let answered = match account.service {
        Service::Codex => {
            crate::commands::get_codex_oauth_quota(app.clone(), app.state(), Some(id), app.state())
                .await
                .is_ok()
        }
        Service::Claude => crate::commands::get_claude_account_quota(app.clone(), app.state(), id)
            .await
            .is_ok(),
        Service::Agy => true,
    };
    let pause = if answered { every } else { RETRY };
    with(|plus| {
        plus.asked
            .insert((account.service, account.id), (now, pause))
    });
    absorb(app, &accounts).await;
    true
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST).await;
        loop {
            let pause = if one(&app).await { GAP } else { IDLE };
            tokio::time::sleep(pause).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::tests::{account, read, NOW};
    use super::*;

    #[test]
    fn asks_the_oldest_account_and_leaves_antigravity_alone() {
        let accounts = [
            account(Service::Agy, "x"),
            account(Service::Agy, "y"),
            account(Service::Codex, "a"),
            account(Service::Codex, "b"),
        ];
        let next = |plus: &Plus, now| {
            due(plus, &accounts, &Cards::default(), now).map(|(a, _)| a.id.clone())
        };
        let mut plus = Plus::default();
        let old = NOW - OTHERS;
        plus.readings.put(Service::Codex, "a", read(1., 9, old - 9));
        plus.readings.put(Service::Codex, "b", read(1., 9, old - 1));
        assert_eq!(next(&plus, NOW).as_deref(), Some("a"));
        plus.asked.insert((Service::Codex, "a".into()), (NOW, 9));
        assert_eq!(next(&plus, NOW).as_deref(), Some("b"));
        plus.readings.put(Service::Codex, "b", read(1., 9, NOW));
        assert_eq!(next(&plus, NOW), None);
        assert_eq!(next(&plus, NOW + 9).as_deref(), Some("a"));
    }

    #[test]
    fn an_announced_reset_makes_every_account_due_once() {
        let accounts = [account(Service::Codex, "a"), account(Service::Codex, "b")];
        let mut plus = Plus::default();
        for id in ["a", "b"] {
            plus.readings.put(Service::Codex, id, read(1., 9, NOW - 60));
        }
        let next =
            |plus: &Plus| due(plus, &accounts, &Cards::default(), NOW).map(|(a, _)| a.id.clone());
        assert_eq!(next(&plus), None);
        plus.posts = vec![announced::tests::post(1, NOW - 30, "all done")];
        assert_eq!(next(&plus).as_deref(), Some("a"));
        plus.readings.put(Service::Codex, "a", read(0., 9, NOW));
        assert_eq!(next(&plus).as_deref(), Some("b"));
        // Asked without an answer: not again and again.
        plus.asked
            .insert((Service::Codex, "b".into()), (NOW, RETRY));
        assert_eq!(next(&plus), None);
    }

    #[test]
    fn the_account_in_use_is_read_more_often_and_a_single_one_never() {
        let accounts = [account(Service::Codex, "a"), account(Service::Codex, "b")];
        let mut plus = Plus::default();
        for id in ["a", "b"] {
            plus.readings
                .put(Service::Codex, id, read(1., 9, NOW - IN_USE));
        }
        let cards = Cards::in_use(Service::Codex, "b");
        let (account, every) = due(&plus, &accounts, &cards, NOW).unwrap();
        assert_eq!((account.id.as_str(), every), ("b", IN_USE));
        assert!(due(&Plus::default(), &accounts[..1], &cards, NOW).is_none());
    }
}
