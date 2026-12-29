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

use serde::Serialize;
use tauri::AppHandle;

use crate::services::subscription::SubscriptionQuota;
use crate::sync_utils::MutexExt;
use accounts::{of, Account, Card, Cards};
use announced::{Announced, Post};
use choose::{Action, Window};
use readings::{Reading, Readings, Service};

pub fn start(app: AppHandle) {
    refresh::start(app.clone());
    announced::start(app);
}

const EARLY_RESET_SHOWN: i64 = 24 * 3600;

#[derive(Default)]
struct Plus {
    readings: Readings,
    /// The account named last time, per service.
    named: HashMap<Service, String>,
    /// When an account was last asked, and how long to leave it alone after that.
    asked: HashMap<(Service, String), (i64, i64)>,
    /// Posts about resets, from the last days.
    posts: Vec<Post>,
}

static PLUS: Mutex<Option<Plus>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Plus) -> R) -> R {
    f(PLUS.lock_recover().get_or_insert_with(|| Plus {
        readings: crate::config::read_json_file(&file()).unwrap_or_default(),
        ..Default::default()
    }))
}

fn file() -> std::path::PathBuf {
    crate::config::get_app_config_dir().join("plus.json")
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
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
    /// Per service: the next reset, the last one, a saved one. Each only if there is one.
    announced: Vec<Announced>,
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
    let changed = with(|plus| {
        let mut changed = false;
        for q in &quotas {
            if let Some(reading) = Reading::from_quota(&q.quota) {
                changed |= plus.readings.put(q.service, &q.account_id, reading);
            }
        }
        for service in Service::ALL {
            let ids: Vec<_> = of(accounts, service).map(|a| a.id.as_str()).collect();
            changed |= plus.readings.keep(service, &ids);
        }
        changed.then(|| plus.readings.clone())
    });
    if let Some(readings) = changed {
        if let Err(error) = crate::config::write_json_file(&file(), &readings) {
            log::warn!("[Plus] readings not saved: {error}");
        }
    }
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
    let known: Vec<_> = accounts
        .iter()
        .filter_map(|a| plus.readings.candidate(service, &a.id, now))
        .collect();
    // Right after the first start the list fills up one by one. A choice between
    // some of the accounts would only jump around.
    let filling = automatic
        && service != Service::Agy
        && accounts.iter().any(|a| {
            plus.readings.get(service, &a.id).is_none()
                && !plus.asked.contains_key(&(service, a.id.clone()))
        });
    if known.len() < 2 || filling {
        return None;
    }
    let (id, action) = choose::best(
        &known,
        cards.current(service),
        plus.named.get(&service).map(String::as_str),
        service.short_in_long(),
        now,
    )?;
    plus.named.insert(service, id.to_string());
    Some(Advice {
        service,
        account_id: id.to_string(),
        login: accounts.iter().find(|a| a.id == id)?.login.clone(),
        action,
        weekly: plus.readings.long(service, id, now),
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
        announced: Service::ALL
            .into_iter()
            .filter(|service| of(&accounts, *service).next().is_some())
            .flat_map(|service| {
                let seen = plus.readings.signs_of_reset(service);
                announced::shown(&plus.posts, service, &seen, now)
            })
            .collect(),
        advice: Service::ALL
            .into_iter()
            .filter_map(|s| advise(plus, &accounts, &cards, s, automatic, now))
            .collect(),
        early_resets: accounts
            .iter()
            .filter_map(|a| {
                let at = plus.readings.get(a.service, &a.id)?.early_reset?;
                (now - at < EARLY_RESET_SHOWN).then(|| EarlyReset {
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
    fn waits_for_all_accounts_then_names_the_week_that_ends_first() {
        let accounts = [account(Service::Codex, "a"), account(Service::Codex, "b")];
        let (mut plus, none) = (Plus::default(), Cards::default());
        plus.readings.put(Service::Codex, "a", read(5., 144, NOW));
        assert_eq!(codex(&mut plus, &accounts, &none), None);
        plus.readings.put(Service::Codex, "b", read(40., 31, NOW));
        let advice = codex(&mut plus, &accounts, &none).unwrap();
        assert_eq!(advice.login, "b@example.test");
        assert_eq!(advice.action, Action::Use);
        assert_eq!(advice.weekly.unwrap().left, 60.);
    }

    #[test]
    fn an_account_that_cannot_be_read_does_not_hold_up_the_advice() {
        let accounts = ["a", "b", "c"].map(|id| account(Service::Codex, id));
        let (mut plus, none) = (Plus::default(), Cards::default());
        plus.readings.put(Service::Codex, "a", read(5., 144, NOW));
        plus.readings.put(Service::Codex, "b", read(40., 31, NOW));
        assert_eq!(codex(&mut plus, &accounts, &none), None);
        plus.asked.insert((Service::Codex, "c".into()), (NOW, 9));
        assert!(codex(&mut plus, &accounts, &none).is_some());
    }

    #[test]
    fn keeps_the_account_in_use_and_names_its_cards() {
        let accounts = [account(Service::Codex, "a"), account(Service::Codex, "b")];
        let mut plus = Plus::default();
        plus.readings.put(Service::Codex, "a", read(3., 167, NOW));
        plus.readings.put(Service::Codex, "b", read(0., 168, NOW));
        let cards = Cards::in_use(Service::Codex, "a");
        let advice = codex(&mut plus, &accounts, &cards).unwrap();
        assert_eq!(advice.action, Action::Keep);
        assert_eq!(advice.cards.len(), 1);
    }

    #[test]
    fn a_single_account_gets_no_advice() {
        let accounts = [account(Service::Claude, "a")];
        let mut plus = Plus::default();
        plus.readings.put(Service::Claude, "a", read(5., 144, NOW));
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
