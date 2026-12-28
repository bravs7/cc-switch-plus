//! CC Switch Plus: additions that live beside the original code.
//!
//! `apply.mjs` connects this module with three lines in `lib.rs`. Everything here goes through
//! functions the app already has: accounts, limits and settings are asked for, never replaced.

mod choose;
mod free_profiles;
mod readings;

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::app_config::AppType;
use crate::commands::{AgyAccountState, ClaudeAccountState, CodexOAuthState};
use crate::services::subscription::SubscriptionQuota;
use crate::store::AppState;
use crate::sync_utils::MutexExt;
use choose::Choice;
use readings::{Reading, Readings, Service};

/// Time between two reads of the same account that is not in use.
const EVERY: i64 = 30 * 60;
const RETRY: i64 = 5 * 60;
/// Pause between two accounts, so they are never asked all at once.
const GAP: Duration = Duration::from_secs(6);
const IDLE: Duration = Duration::from_secs(60);
const FIRST: Duration = Duration::from_secs(45);
const EARLY_RESET_SHOWN: i64 = 24 * 3600;

#[derive(Default)]
struct Plus {
    readings: Readings,
    /// The account named last time, per service.
    held: HashMap<Service, String>,
    /// When an account may be asked again.
    next_try: HashMap<(Service, String), i64>,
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

struct Account {
    service: Service,
    id: String,
    login: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRef {
    app: String,
    id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Advice {
    service: Service,
    account_id: String,
    login: String,
    /// Set when every account is used up: this one is back first, at this time.
    back_at: Option<i64>,
    weekly_left: Option<f64>,
    weekly_resets_at: Option<i64>,
    /// Cards bound to the account, so one click on them switches to it.
    providers: Vec<ProviderRef>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarlyReset {
    service: Service,
    account_id: String,
    at: i64,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlusState {
    advice: Vec<Advice>,
    early_resets: Vec<EarlyReset>,
    /// Latest answers read in the background, so the page shows what the advice is based on.
    codex_quotas: HashMap<String, SubscriptionQuota>,
    claude_quotas: HashMap<String, SubscriptionQuota>,
}

/// Accounts that can be used. One that needs a new sign-in is left out.
async fn accounts(app: &AppHandle) -> Vec<Account> {
    let mut all = Vec::new();
    let mut add = |service, id, login| all.push(Account { service, id, login });
    if let Some(state) = app.try_state::<CodexOAuthState>() {
        for a in state.0.list_accounts().await {
            if !a.reauth_required {
                add(Service::Codex, a.id, a.login);
            }
        }
    }
    if let Some(state) = app.try_state::<ClaudeAccountState>() {
        for a in state.0.list().await {
            if !a.requires_reauth {
                let login = a.label();
                add(Service::Claude, a.id, login);
            }
        }
    }
    if let Some(state) = app.try_state::<AgyAccountState>() {
        for a in state.0.list().await {
            if !a.requires_reauth {
                let login = a.label();
                add(Service::Agy, a.id, login);
            }
        }
    }
    all
}

/// Takes over what the app has read itself and forgets removed accounts.
async fn absorb(app: &AppHandle, accounts: &[Account]) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let cache = &state.usage_cache;
    let mut found = Vec::new();
    for a in accounts {
        let read = |q: &SubscriptionQuota| Reading::from_quota(q);
        let reading = match a.service {
            Service::Codex => cache.with_codex_oauth(&a.id, read).flatten(),
            Service::Claude => cache.with_claude_account(&a.id, read).flatten(),
            Service::Agy => match app.try_state::<AgyAccountState>() {
                Some(agy) => agy.0.last_quota(&a.id).await.as_ref().and_then(read),
                None => None,
            },
        };
        found.extend(reading.map(|r| (a.service, a.id.as_str(), r)));
    }
    let changed = with(|plus| {
        let mut changed = false;
        for (service, id, reading) in found {
            changed |= plus.readings.put(service, id, reading);
        }
        for service in Service::ALL {
            let ids: Vec<String> = of(accounts, service).map(|a| a.id.clone()).collect();
            changed |= plus.readings.keep(service, &ids);
        }
        changed.then(|| plus.readings.clone())
    });
    if let Some(readings) = changed {
        if let Err(error) = crate::config::write_json_file(&file(), &readings) {
            log::warn!("[Plus] readings not saved: {error}");
        }
    }
}

fn of(accounts: &[Account], service: Service) -> impl Iterator<Item = &Account> {
    accounts.iter().filter(move |a| a.service == service)
}

/// The advice for one service. With a single account there is nothing to choose.
///
/// `automatic`: limits are also read in the background.
fn advise(
    plus: &mut Plus,
    accounts: &[Account],
    service: Service,
    automatic: bool,
    now: i64,
) -> Option<Advice> {
    let ids: Vec<&Account> = of(accounts, service).collect();
    if ids.len() < 2 {
        return None;
    }
    let known: Vec<_> = ids
        .iter()
        .filter_map(|a| plus.readings.candidate(service, &a.id, now))
        .collect();
    // Right after the first start the list fills up one by one. A choice between
    // some of the accounts would only jump around.
    let filling = automatic
        && service != Service::Agy
        && ids.iter().any(|a| {
            plus.readings.get(service, &a.id).is_none()
                && !plus.next_try.contains_key(&(service, a.id.clone()))
        });
    if known.len() < 2 || filling {
        return None;
    }
    let held = plus.held.get(&service).map(String::as_str);
    let (id, back_at) = match choose::best(&known, held, service.short_in_long(), now)? {
        Choice::Now(id) => (id, None),
        Choice::Wait(id, at) => (id, Some(at)),
    };
    plus.held.insert(service, id.clone());
    let weekly = plus.readings.long(service, &id, now);
    Some(Advice {
        service,
        login: ids.iter().find(|a| a.id == id)?.login.clone(),
        back_at,
        weekly_left: weekly.map(|w| w.0),
        weekly_resets_at: weekly.and_then(|w| w.1),
        providers: Vec::new(),
        account_id: id,
    })
}

fn bound_providers(state: &AppState, advice: &mut Advice) {
    let app = match advice.service {
        Service::Codex => AppType::Codex,
        Service::Claude => AppType::Claude,
        Service::Agy => AppType::Agy,
    };
    let Ok(rows) = state.db.get_provider_rows(&app) else {
        return;
    };
    let wanted = Some(advice.account_id.as_str());
    for (id, provider) in &rows.readable {
        let bound = provider
            .meta
            .as_ref()
            .and_then(|m| m.managed_account_id_for(advice.service.auth_provider()));
        if bound.as_deref().map(str::trim) == wanted {
            advice.providers.push(ProviderRef {
                app: app.as_str().to_string(),
                id: id.clone(),
            });
        }
    }
}

#[tauri::command]
pub async fn plus_state(app: AppHandle) -> Result<PlusState, String> {
    let accounts = accounts(&app).await;
    absorb(&app, &accounts).await;
    let now = now();
    let automatic = !crate::settings::get_settings().official_quota_manual_only;
    let mut result = with(|plus| PlusState {
        advice: Service::ALL
            .into_iter()
            .filter_map(|s| advise(plus, &accounts, s, automatic, now))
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
        ..Default::default()
    });
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        for advice in &mut result.advice {
            bound_providers(&state, advice);
        }
        for a in &accounts {
            let good = |q: &SubscriptionQuota| q.success.then(|| q.clone());
            let cache = &state.usage_cache;
            match a.service {
                Service::Codex => {
                    if let Some(q) = cache.with_codex_oauth(&a.id, good).flatten() {
                        result.codex_quotas.insert(a.id.clone(), q);
                    }
                }
                Service::Claude => {
                    if let Some(q) = cache.with_claude_account(&a.id, good).flatten() {
                        result.claude_quotas.insert(a.id.clone(), q);
                    }
                }
                Service::Agy => {}
            }
        }
        result
    })
    .await
    .map_err(|error| error.to_string())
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

/// The next account whose limits are due. Antigravity is left to the app: only the account
/// in use can be read, and that starts its command-line tool.
fn due<'a>(plus: &Plus, accounts: &'a [Account], now: i64) -> Option<&'a Account> {
    accounts
        .iter()
        .filter(|a| a.service != Service::Agy)
        // One account needs no advice, and its own card already reads it.
        .filter(|a| of(accounts, a.service).nth(1).is_some())
        .filter(|a| {
            let read = plus.readings.get(a.service, &a.id).map_or(0, |r| r.at);
            let next = plus.next_try.get(&(a.service, a.id.clone())).copied();
            now >= next.unwrap_or(0) && now - read >= EVERY
        })
        .min_by_key(|a| plus.readings.get(a.service, &a.id).map_or(0, |r| r.at))
}

/// Reads one due account. Returns whether there was one.
async fn refresh_one(app: &AppHandle) -> bool {
    // "Query quota automatically" is off: nothing is asked without a click.
    if crate::settings::get_settings().official_quota_manual_only {
        return false;
    }
    let accounts = accounts(app).await;
    absorb(app, &accounts).await;
    let now = now();
    let Some((service, id)) =
        with(|plus| due(plus, &accounts, now).map(|a| (a.service, a.id.clone())))
    else {
        return false;
    };
    let answered = match service {
        Service::Codex => crate::commands::get_codex_oauth_quota(
            app.clone(),
            app.state(),
            Some(id.clone()),
            app.state(),
        )
        .await
        .is_ok(),
        Service::Claude => {
            crate::commands::get_claude_account_quota(app.clone(), app.state(), id.clone())
                .await
                .is_ok()
        }
        Service::Agy => true,
    };
    let wait = if answered { EVERY } else { RETRY };
    with(|plus| plus.next_try.insert((service, id), now + wait));
    absorb(app, &accounts).await;
    true
}

pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST).await;
        loop {
            let pause = if refresh_one(&app).await { GAP } else { IDLE };
            tokio::time::sleep(pause).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1_800_000_000;

    fn account(service: Service, id: &str) -> Account {
        Account {
            service,
            id: id.into(),
            login: format!("{id}@example.test"),
        }
    }
    fn read(used: f64, hours: i64, at: i64) -> Reading {
        serde_json::from_value(serde_json::json!({
            "at": at,
            "long": {"left": 100. - used, "resets_at": NOW + hours * 3600, "span": 604_800},
        }))
        .unwrap()
    }

    #[test]
    fn names_the_account_whose_week_ends_first() {
        let accounts = [account(Service::Codex, "a"), account(Service::Codex, "b")];
        let mut plus = Plus::default();
        plus.readings.put(Service::Codex, "a", read(5., 144, NOW));
        assert_eq!(
            advise(&mut plus, &accounts, Service::Codex, true, NOW),
            None
        );
        plus.readings.put(Service::Codex, "b", read(40., 31, NOW));
        let advice = advise(&mut plus, &accounts, Service::Codex, true, NOW).unwrap();
        assert_eq!(advice.login, "b@example.test");
        assert_eq!(advice.weekly_left, Some(60.));
        assert_eq!(advice.back_at, None);
    }

    #[test]
    fn a_single_account_gets_no_advice_and_no_extra_reads() {
        let accounts = [account(Service::Claude, "a")];
        let mut plus = Plus::default();
        plus.readings.put(Service::Claude, "a", read(5., 144, NOW));
        assert_eq!(
            advise(&mut plus, &accounts, Service::Claude, true, NOW),
            None
        );
        assert!(due(&Plus::default(), &accounts, NOW).is_none());
    }

    #[test]
    fn waits_for_all_accounts_after_the_first_start() {
        let accounts = ["a", "b", "c"].map(|id| account(Service::Codex, id));
        let mut plus = Plus::default();
        plus.readings.put(Service::Codex, "a", read(5., 144, NOW));
        plus.readings.put(Service::Codex, "b", read(5., 100, NOW));
        assert_eq!(
            advise(&mut plus, &accounts, Service::Codex, true, NOW),
            None
        );
        // The third one was asked but did not answer: no reason to wait longer.
        plus.next_try.insert((Service::Codex, "c".into()), NOW);
        assert!(advise(&mut plus, &accounts, Service::Codex, true, NOW).is_some());
    }

    #[test]
    fn asks_the_oldest_account_and_leaves_antigravity_alone() {
        let accounts = [
            account(Service::Agy, "g1"),
            account(Service::Agy, "g2"),
            account(Service::Codex, "a"),
            account(Service::Codex, "b"),
        ];
        let mut plus = Plus::default();
        plus.readings
            .put(Service::Codex, "a", read(5., 9, NOW - 2000));
        plus.readings
            .put(Service::Codex, "b", read(5., 9, NOW - 4000));
        assert_eq!(due(&plus, &accounts, NOW).unwrap().id, "b");
        plus.next_try.insert((Service::Codex, "b".into()), NOW + 9);
        assert_eq!(due(&plus, &accounts, NOW).unwrap().id, "a");
        plus.readings
            .put(Service::Codex, "a", read(5., 9, NOW - 100));
        assert!(due(&plus, &accounts, NOW).is_none());
    }
}
