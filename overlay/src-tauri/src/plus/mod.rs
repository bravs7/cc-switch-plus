//! CC Switch Plus: additions that live beside the original code.
//!
//! `apply.mjs` connects this module at three places in `lib.rs`. Everything here goes through
//! functions the app already has: accounts, limits and settings are asked for, never replaced.

mod accounts;
mod announced;
mod choose;
mod free_profiles;
mod readings;
mod refresh;

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::services::subscription::SubscriptionQuota;
use crate::sync_utils::MutexExt;
use accounts::{of, Account, Card, Cards};
use announced::{News, Post};
use choose::{Action, Window};
use readings::{Reading, Readings, Service};

pub fn start(app: AppHandle) {
    refresh::start(app.clone());
    announced::start(app);
}

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;
const EARLY_RESET_SHOWN: i64 = DAY;
/// Without an answer from the lists for this long, nothing is said about what they lack.
const CHECKED: i64 = 2 * HOUR;

/// What is kept across restarts, in `plus.json`: ids CC Switch uses for accounts, percentages,
/// times and public posts. No sign-ins.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    posts: Vec<Post>,
    #[serde(flatten)]
    readings: Readings,
}

#[derive(Default)]
struct Plus {
    saved: Saved,
    /// The account named last time, per service.
    named: HashMap<Service, String>,
    /// When an account was last asked, and how long to leave it alone after that.
    asked: HashMap<(Service, String), (i64, i64)>,
    /// When the lists last answered, per service.
    checked: HashMap<Service, i64>,
}

impl Plus {
    fn save(&self) {
        if let Err(error) = crate::config::write_json_file(&file(), &self.saved) {
            log::warn!("[Plus] not saved: {error}");
        }
    }
}

static PLUS: Mutex<Option<Plus>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Plus) -> R) -> R {
    f(PLUS.lock_recover().get_or_insert_with(|| Plus {
        saved: crate::config::load_json_or_set_aside(&file(), "Plus"),
        ..Default::default()
    }))
}

fn file() -> std::path::PathBuf {
    crate::config::get_app_config_dir().join("plus.json")
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn unix(time: &str) -> Option<i64> {
    let time = chrono::DateTime::parse_from_rfc3339(time).ok()?;
    Some(time.timestamp())
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Advice {
    service: Service,
    account_id: String,
    login: String,
    #[serde(flatten)]
    action: Action,
    weekly: Option<Window>,
    /// Cards bound to the account, so one click on them switches to it.
    cards: Vec<Card>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarlyReset {
    service: Service,
    account_id: String,
    at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quota {
    service: Service,
    account_id: String,
    quota: SubscriptionQuota,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlusState {
    advice: Vec<Advice>,
    early_resets: Vec<EarlyReset>,
    /// Announced resets and extra usage, per service with accounts.
    news: Vec<News>,
    /// Latest answers read in the background, so the page shows what the advice is based on.
    quotas: Vec<Quota>,
}

/// Takes over what the app has read itself, forgets removed accounts and returns the answers.
async fn absorb(app: &AppHandle, accounts: &[Account]) -> Vec<Quota> {
    let mut quotas = Vec::new();
    for account in accounts {
        if let Some(quota) = accounts::quota(app, account).await {
            quotas.push(Quota {
                service: account.service,
                account_id: account.id.clone(),
                quota,
            });
        }
    }
    with(|plus| {
        let Saved { posts, readings } = &mut plus.saved;
        let mut changed = false;
        for service in Service::ALL {
            let ids: Vec<_> = of(accounts, service).map(|a| a.id.as_str()).collect();
            changed |= readings.keep(service, &ids, now());
        }
        for q in &quotas {
            let reading = Reading::from_quota(&q.quota);
            // One from a clock that was ahead would keep out all others until then.
            if let Some(reading) = reading.filter(|r| r.at <= now() + HOUR) {
                changed |= readings.put(q.service, &q.account_id, reading);
            }
        }
        for service in Service::ALL {
            changed |= announced::settle(posts, service, &readings.signs_of_reset(service));
        }
        if changed {
            plus.save();
        }
    });
    quotas
}

/// The advice for one service. With a single account there is nothing to choose.
///
/// `automatic`: limits are also read in the background.
fn advise(
    plus: &mut Plus,
    accounts: &[Account],
    cards: &Cards,
    service: Service,
    automatic: bool,
    now: i64,
) -> Option<Advice> {
    let accounts: Vec<&Account> = of(accounts, service).collect();
    let candidate = |a: &&Account| plus.saved.readings.candidate(service, &a.id, now);
    let known: Vec<_> = accounts.iter().filter_map(candidate).collect();
    // After a start or a long break the readings come in one by one. A choice between some
    // of the accounts would only jump around.
    let asked = |a: &&Account| {
        let last = plus.asked.get(&(service, a.id.clone()));
        last.is_some_and(|(at, _)| now - at <= readings::USABLE)
    };
    let coming = automatic
        && service != Service::Agy
        && accounts.iter().any(|a| candidate(a).is_none() && !asked(a));
    if known.len() < 2 || coming {
        return None;
    }
    let (id, action) = choose::best(
        &known,
        cards.current(service),
        plus.named.get(&service).map(String::as_str),
        service.short_in_long(),
        now,
    )?;
    // An account that cannot be read may still have something left.
    if matches!(action, Action::Wait(_)) && known.len() < accounts.len() {
        return None;
    }
    plus.named.insert(service, id.to_string());
    Some(Advice {
        service,
        account_id: id.to_string(),
        login: accounts.iter().find(|a| a.id == id)?.login.clone(),
        action,
        weekly: plus.saved.readings.long(service, id, now),
        cards: cards.of(service, id),
    })
}

#[tauri::command]
pub async fn plus_state(app: AppHandle) -> Result<PlusState, String> {
    let accounts = accounts::list(&app).await;
    let quotas = absorb(&app, &accounts).await;
    let cards = Cards::load(&app).await;
    let automatic = !crate::settings::get_settings().official_quota_manual_only;
    let now = now();
    Ok(with(|plus| PlusState {
        // The lists are not asked either while limits are only read by hand.
        news: Service::ALL
            .into_iter()
            .filter(|service| automatic && of(&accounts, *service).next().is_some())
            .map(|service| {
                let checked = plus.checked.get(&service);
                let checked = checked.is_some_and(|at| now - at < CHECKED);
                announced::news(&plus.saved.posts, service, checked, now)
            })
            .collect(),
        advice: Service::ALL
            .into_iter()
            .filter_map(|s| advise(plus, &accounts, &cards, s, automatic, now))
            .collect(),
        early_resets: accounts
            .iter()
            .filter_map(|a| {
                let at = plus.saved.readings.get(a.service, &a.id)?.early_reset?;
                // An announced one is named for the whole service already.
                let known = announced::explains(&plus.saved.posts, a.service, at);
                (!known && now - at < EARLY_RESET_SHOWN).then(|| EarlyReset {
                    service: a.service,
                    account_id: a.id.clone(),
                    at,
                })
            })
            .collect(),
        quotas,
    }))
}

#[tauri::command]
pub async fn plus_free_profiles() -> Result<Vec<free_profiles::FreeProfile>, String> {
    tauri::async_runtime::spawn_blocking(|| free_profiles::list(now()))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn plus_open_free_profile(number: u32) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || free_profiles::open(number, now()))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    pub const NOW: i64 = 1_800_000_000;

    pub fn account(service: Service, id: &str) -> Account {
        Account {
            service,
            id: id.into(),
            login: format!("{id}@example.test"),
        }
    }
    /// A weekly limit that is used by `used` percent and ends in `hours`.
    pub fn read(used: f64, hours: i64, at: i64) -> Reading {
        serde_json::from_value(serde_json::json!({
            "at": at,
            "long": {"left": 100. - used, "resetsAt": NOW + hours * 3600},
        }))
        .unwrap()
    }
    fn codex(plus: &mut Plus, accounts: &[Account], cards: &Cards) -> Option<Advice> {
        advise(plus, accounts, cards, Service::Codex, true, NOW)
    }

    #[test]
    fn waits_for_all_accounts_then_names_one() {
        let accounts = [account(Service::Codex, "a"), account(Service::Codex, "b")];
        let (mut plus, none) = (Plus::default(), Cards::default());
        plus.saved
            .readings
            .put(Service::Codex, "a", read(5., 144, NOW));
        assert_eq!(codex(&mut plus, &accounts, &none), None);
        plus.saved
            .readings
            .put(Service::Codex, "b", read(40., 31, NOW));
        let advice = codex(&mut plus, &accounts, &none).unwrap();
        assert_eq!(advice.login, "b@example.test");
        assert_eq!(advice.action, Action::Use);
        assert_eq!(advice.weekly.unwrap().left, 60.);
    }

    #[test]
    fn an_account_that_cannot_be_read_does_not_hold_up_the_advice() {
        let accounts = ["a", "b", "c"].map(|id| account(Service::Codex, id));
        let (mut plus, none) = (Plus::default(), Cards::default());
        plus.saved
            .readings
            .put(Service::Codex, "a", read(5., 144, NOW));
        plus.saved
            .readings
            .put(Service::Codex, "b", read(40., 31, NOW));
        assert_eq!(codex(&mut plus, &accounts, &none), None);
        plus.asked.insert((Service::Codex, "c".into()), (NOW, 9));
        assert!(codex(&mut plus, &accounts, &none).is_some());
    }

    #[test]
    fn after_a_long_break_the_advice_waits_for_new_readings() {
        let accounts = ["a", "b", "c"].map(|id| account(Service::Codex, id));
        let (mut plus, none) = (Plus::default(), Cards::default());
        for (id, at) in [("a", NOW), ("b", NOW), ("c", NOW - 9 * HOUR)] {
            let reading = read(40., 31, at);
            plus.saved.readings.put(Service::Codex, id, reading);
        }
        let asked = (Service::Codex, "c".to_string());
        plus.asked.insert(asked.clone(), (NOW - 9 * HOUR, 9));
        assert_eq!(codex(&mut plus, &accounts, &none), None);
        plus.asked.insert(asked, (NOW, 9));
        assert!(codex(&mut plus, &accounts, &none).is_some());
        // Used up is only said when that is known of all.
        for id in ["a", "b"] {
            let reading = read(100., 31, NOW + 1);
            plus.saved.readings.put(Service::Codex, id, reading);
        }
        assert_eq!(codex(&mut plus, &accounts, &none), None);
        let accounts = &accounts[..2];
        let advice = codex(&mut plus, accounts, &none).unwrap();
        assert!(matches!(advice.action, Action::Wait(_)));
    }

    /// Up to 4.0.65+2 the file held the readings alone.
    #[test]
    fn reads_the_file_of_earlier_versions() {
        let old = r#"{"codex":{"a":{"at":1800000000,"long":{"left":60.0,"resetsAt":1800009000}}}}"#;
        let mut saved: Saved = serde_json::from_str(old).unwrap();
        assert_eq!(saved.readings.get(Service::Codex, "a").unwrap().at, NOW);
        saved.posts = vec![announced::tests::post(1, NOW, "all done")];
        let text = serde_json::to_string(&saved).unwrap();
        let back: Saved = serde_json::from_str(&text).unwrap();
        assert_eq!(back.readings, saved.readings);
        assert_eq!(back.posts, saved.posts);
    }

    #[test]
    fn keeps_the_account_in_use_and_names_its_cards() {
        let accounts = [account(Service::Codex, "a"), account(Service::Codex, "b")];
        let mut plus = Plus::default();
        plus.saved
            .readings
            .put(Service::Codex, "a", read(3., 167, NOW));
        plus.saved
            .readings
            .put(Service::Codex, "b", read(0., 168, NOW));
        let cards = Cards::in_use(Service::Codex, "a");
        let advice = codex(&mut plus, &accounts, &cards).unwrap();
        assert_eq!(advice.action, Action::Keep);
        assert_eq!(advice.cards.len(), 1);
    }

    #[test]
    fn a_single_account_gets_no_advice() {
        let accounts = [account(Service::Claude, "a")];
        let mut plus = Plus::default();
        plus.saved
            .readings
            .put(Service::Claude, "a", read(5., 144, NOW));
        let cards = Cards::default();
        let advice = advise(&mut plus, &accounts, &cards, Service::Claude, true, NOW);
        assert_eq!(advice, None);
    }

    /// The interface reads these names.
    #[test]
    fn advice_has_the_shape_the_interface_expects() {
        let advice = |action| {
            serde_json::to_value(Advice {
                service: Service::Codex,
                account_id: "a".into(),
                login: "a@example.test".into(),
                action,
                weekly: Some(Window {
                    left: 60.,
                    resets_at: Some(9),
                }),
                cards: vec![],
            })
            .unwrap()
        };
        assert_eq!(
            advice(Action::Wait(5)),
            serde_json::json!({
                "service": "codex", "accountId": "a", "login": "a@example.test",
                "kind": "wait", "backAt": 5,
                "weekly": {"left": 60., "resetsAt": 9}, "cards": [],
            })
        );
        assert_eq!(advice(Action::Keep)["kind"], "keep");
        assert_eq!(advice(Action::Use)["kind"], "use");
    }
}
