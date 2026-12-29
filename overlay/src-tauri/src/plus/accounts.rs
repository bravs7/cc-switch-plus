//! What CC Switch knows about its accounts. Read from the app, never changed.

use std::collections::HashMap;

use serde::Serialize;
use tauri::{AppHandle, Manager};

use super::readings::Service;
use crate::app_config::AppType;
use crate::commands::{AgyAccountState, ClaudeAccountState, CodexOAuthState};
use crate::services::subscription::SubscriptionQuota;
use crate::store::AppState;

#[derive(Clone, Debug)]
pub struct Account {
    pub service: Service,
    pub id: String,
    pub login: String,
}

pub fn of(accounts: &[Account], service: Service) -> impl Iterator<Item = &Account> {
    accounts.iter().filter(move |a| a.service == service)
}

/// Accounts that can be used. One that needs a new sign-in is left out.
pub async fn list(app: &AppHandle) -> Vec<Account> {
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

/// The last limits the app itself has read for an account.
pub async fn quota(app: &AppHandle, account: &Account) -> Option<SubscriptionQuota> {
    let cache = &app.try_state::<AppState>()?.usage_cache;
    let good = |q: &SubscriptionQuota| q.success.then(|| q.clone());
    match account.service {
        Service::Codex => cache.with_codex_oauth(&account.id, good).flatten(),
        Service::Claude => cache.with_claude_account(&account.id, good).flatten(),
        Service::Agy => {
            let state = app.try_state::<AgyAccountState>()?;
            let last = state.0.last_quota(&account.id).await;
            last.filter(|q| q.success)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    app: String,
    id: String,
}

/// Which provider cards belong to which account, and the account in use per service.
#[derive(Default)]
pub struct Cards {
    bound: HashMap<(Service, String), Vec<Card>>,
    current: HashMap<Service, String>,
}

impl Cards {
    pub async fn load(app: &AppHandle) -> Self {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || Self::read(&app))
            .await
            .unwrap_or_default()
    }

    fn read(app: &AppHandle) -> Self {
        let mut cards = Self::default();
        let Some(state) = app.try_state::<AppState>() else {
            return cards;
        };
        for service in Service::ALL {
            let kind = match service {
                Service::Codex => AppType::Codex,
                Service::Claude => AppType::Claude,
                Service::Agy => AppType::Agy,
            };
            let Ok(rows) = state.db.get_provider_rows(&kind) else {
                continue;
            };
            let current = crate::settings::get_effective_current_provider(&state.db, &kind)
                .ok()
                .flatten();
            for (id, provider) in &rows.readable {
                let account = provider
                    .meta
                    .as_ref()
                    .and_then(|m| m.managed_account_id_for(service.auth_provider()));
                let Some(account) = account.map(|a| a.trim().to_string()) else {
                    continue;
                };
                let card = Card {
                    app: kind.as_str().to_string(),
                    id: id.clone(),
                };
                cards.add(service, account, card, current.as_ref() == Some(id));
            }
        }
        cards
    }

    fn add(&mut self, service: Service, account: String, card: Card, in_use: bool) {
        if in_use {
            self.current.insert(service, account.clone());
        }
        self.bound.entry((service, account)).or_default().push(card);
    }

    pub fn of(&self, service: Service, account: &str) -> Vec<Card> {
        let key = (service, account.to_string());
        self.bound.get(&key).cloned().unwrap_or_default()
    }

    pub fn current(&self, service: Service) -> Option<&str> {
        self.current.get(&service).map(String::as_str)
    }

    #[cfg(test)]
    pub fn in_use(service: Service, account: &str) -> Self {
        let mut cards = Self::default();
        let card = Card {
            app: "codex".into(),
            id: "card".into(),
        };
        cards.add(service, account.into(), card, true);
        cards
    }
}
