//! The portable Claude desktop profiles with Free accounts.
//!
//! Only two files per profile are read, both written by that portable app:
//! `manager-usage.json` and `plan-usage-history.json`. Sign-ins are never read, nothing is
//! sent, and only the portable app itself is started, never the official one.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::live::engine::sha256_hex;
use crate::services::subscription::{
    CredentialStatus, QuotaTier, SubscriptionQuota, TIER_FIVE_HOUR, TIER_SEVEN_DAY,
};

const FILE: &str = "plus-free-profiles.json";
/// A reading without a known reset is shown for this long.
const FRESH: i64 = 900;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Config {
    root: PathBuf,
    profiles: Vec<Profile>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Profile {
    number: u32,
    instance: String,
    /// SHA-256 over the instance, its account key and its e-mail: notices a changed account.
    identity: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FreeProfile {
    number: u32,
    login: Option<String>,
    running: bool,
    problem: Option<&'static str>,
    quota: Option<SubscriptionQuota>,
}

impl Config {
    fn load() -> Option<Self> {
        let own = crate::config::get_app_config_dir().join(FILE);
        // Set up once by the separate Claude Free Profiles app.
        let earlier = dirs::data_local_dir()?.join("ClaudeFreeProfiles/bindings.json");
        let path = if own.is_file() { &own } else { &earlier };
        let config: Self = serde_json::from_value(read(path, 16 * 1024)?).ok()?;
        if !config.valid() {
            return None;
        }
        if !own.is_file() {
            if let Err(error) = crate::config::write_json_file(&own, &config) {
                log::warn!("[Plus] Free profiles not taken over: {error}");
            }
        }
        Some(config)
    }

    fn valid(&self) -> bool {
        self.root.is_absolute()
            && (1..=9).contains(&self.profiles.len())
            && self.profiles.iter().all(|p| {
                let number = p.instance.strip_prefix("Claude").unwrap_or("");
                let named = p.instance == "Main"
                    || (1..=6).contains(&number.len())
                        && number.bytes().all(|b| b.is_ascii_digit());
                named && p.identity.len() == 64
            })
    }

    fn folder(&self, profile: &Profile) -> PathBuf {
        if profile.instance == "Main" {
            self.root.join("profile")
        } else {
            self.root.join("profiles").join(&profile.instance)
        }
    }

    fn program(&self) -> PathBuf {
        self.root.join("app-latest").join("claude.exe")
    }
}

fn read(path: &Path, max: u64) -> Option<Value> {
    if std::fs::metadata(path).ok()?.len() > max {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

/// Unix seconds from seconds, milliseconds or ISO text.
fn time(value: &Value) -> Option<i64> {
    let seconds = match value {
        Value::String(text) => chrono::DateTime::parse_from_rfc3339(text).ok()?.timestamp(),
        _ => match value.as_i64()? {
            n if n >= 1_000_000_000_000 => n / 1000,
            n => n,
        },
    };
    (seconds > 0).then_some(seconds)
}

fn percent(value: &Value) -> Option<f64> {
    value.as_f64().filter(|p| (0. ..=100.).contains(p))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    used: f64,
    at: i64,
    reset: Option<i64>,
}

impl Sample {
    fn parse(window: &Value, observed: Option<i64>, minutes: i64, now: i64) -> Option<Self> {
        let at = time(&window["observed_at"])
            .or(observed)
            .filter(|at| *at <= now + 60)?;
        let reset = time(&window["resets_at"]).or_else(|| time(&window["resetsAt"]));
        if reset.is_some_and(|end| end <= at || end > at + minutes * 60 + 300) {
            return None;
        }
        Some(Self {
            used: percent(&window["percentage"])?,
            at,
            reset,
        })
    }

    fn current(self, now: i64) -> bool {
        self.reset.map_or(now - self.at <= FRESH, |end| end > now)
    }
}

struct Snapshot {
    login: String,
    five: Option<Sample>,
    week: Option<Sample>,
    pid: u32,
    started: i64,
}

fn snapshot(
    main: &Value,
    history: Option<&Value>,
    profile: &Profile,
    now: i64,
) -> Result<Snapshot, &'static str> {
    let text = |name: &str| main[name].as_str().unwrap_or("");
    if main["schema_version"] != 1
        || text("source") != "lugia-sseUsage"
        || text("instance") != profile.instance
    {
        return Err("No reading yet, open it once in the portable app");
    }
    let (login, key) = (text("account_email"), text("account_key"));
    let identity = format!(
        "{}\0{key}\0{}",
        profile.instance,
        login.trim().to_lowercase()
    );
    if sha256_hex(identity.as_bytes()) != profile.identity {
        return Err("Another account is signed in here");
    }
    let (five, week) = (&main["five_hour"], &main["weekly"]);
    // One window's time must never make the other one look new.
    let shared = (time(&five["observed_at"]).is_none() && time(&week["observed_at"]).is_none())
        .then(|| time(&main["observed_at"]))
        .flatten();
    let mut found = Snapshot {
        login: login.to_string(),
        five: Sample::parse(five, shared, 300, now),
        week: Sample::parse(week, shared, 10_080, now),
        pid: 0,
        started: time(&main["started_at"]).unwrap_or(0),
    };
    if time(&main["heartbeat_at"]).is_some_and(|at| (-5..30).contains(&(now - at))) {
        found.pid = main["pid"]
            .as_u64()
            .and_then(|p| p.try_into().ok())
            .unwrap_or(0);
    }
    let samples = history
        .filter(|h| h["version"] == 2)
        .and_then(|h| h["samples"].as_array());
    for item in samples.into_iter().flatten().rev().take(12_000) {
        let Some(at) = time(&item["t"]).filter(|at| *at <= now + 60) else {
            continue;
        };
        // The newest come first, so there is mostly nothing more to look at.
        if [found.five, found.week]
            .iter()
            .all(|w| w.is_some_and(|w| at <= w.at))
        {
            continue;
        }
        let org = item["org"].as_str().unwrap_or("");
        if org.is_empty() || sha256_hex(format!("{}\0{org}", profile.instance).as_bytes()) != key {
            continue;
        }
        for (window, name) in [(&mut found.five, "fh"), (&mut found.week, "sd")] {
            let newer = window.is_none_or(|w| at > w.at);
            if let Some(used) = percent(&item["u"][name]).filter(|_| newer) {
                let reset = window.and_then(|w| w.reset).filter(|end| *end > at);
                *window = Some(Sample { used, at, reset });
            }
        }
    }
    Ok(found)
}

/// The reading in the shape CC Switch already knows how to draw.
fn quota(found: &Snapshot, now: i64) -> Option<SubscriptionQuota> {
    let windows = [(TIER_FIVE_HOUR, found.five), (TIER_SEVEN_DAY, found.week)];
    let current: Vec<_> = windows
        .into_iter()
        .filter_map(|(name, sample)| Some((name, sample.filter(|s| s.current(now))?)))
        .collect();
    let oldest = current.iter().map(|(_, s)| s.at).min()?;
    let tiers = current
        .iter()
        .map(|(name, sample)| QuotaTier {
            name: name.to_string(),
            utilization: sample.used,
            resets_at: sample
                .reset
                .and_then(|end| chrono::DateTime::from_timestamp(end, 0))
                .map(|end| end.to_rfc3339()),
            pace_window: Default::default(),
            used_value_usd: None,
            max_value_usd: None,
        })
        .collect();
    let mut quota = SubscriptionQuota::not_found("claude");
    quota.credential_status = CredentialStatus::Valid;
    quota.success = true;
    quota.tiers = tiers;
    quota.queried_at = Some(oldest * 1000);
    Some(quota)
}

fn look(config: &Config, profile: &Profile, now: i64) -> Result<Snapshot, &'static str> {
    let folder = config.folder(profile);
    let main = read(&folder.join("manager-usage.json"), 128 * 1024)
        .ok_or("No reading yet, open it once in the portable app")?;
    let history = read(&folder.join("plan-usage-history.json"), 4 * 1024 * 1024);
    snapshot(&main, history.as_ref(), profile, now)
}

pub fn list(now: i64) -> Vec<FreeProfile> {
    let Some(config) = Config::load() else {
        return Vec::new();
    };
    let program = config.program();
    config
        .profiles
        .iter()
        .map(|profile| match look(&config, profile, now) {
            Ok(found) => FreeProfile {
                number: profile.number,
                running: process::is(found.pid, &program, found.started),
                quota: quota(&found, now),
                login: Some(found.login),
                problem: None,
            },
            Err(problem) => FreeProfile {
                number: profile.number,
                login: None,
                running: false,
                problem: Some(problem),
                quota: None,
            },
        })
        .collect()
}

/// Brings the profile's window to the front, or starts it.
pub fn open(number: u32, now: i64) -> Result<(), String> {
    let config = Config::load().ok_or("No Free profiles are set up")?;
    let profile = config
        .profiles
        .iter()
        .find(|p| p.number == number)
        .ok_or("Unknown profile")?;
    let found = look(&config, profile, now)?;
    let program = config.program();
    if process::is(found.pid, &program, found.started) && process::focus(found.pid) {
        return Ok(());
    }
    if !program.is_file() || !config.root.join("manager-usage-bridge.cjs").is_file() {
        return Err("The portable Claude app was not found".into());
    }
    if config
        .root
        .join(".updates")
        .join("activation.lock")
        .exists()
    {
        return Err("The portable Claude app is being updated".into());
    }
    std::process::Command::new(&program)
        .arg(format!("--instance={}", profile.instance))
        .current_dir(&config.root)
        .env("CLAUDE_HUB_ROOT", &config.root)
        .env_remove("ELECTRON_RUN_AS_NODE")
        .env_remove("NODE_OPTIONS")
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("The profile could not be opened: {error}"))
}

#[cfg(windows)]
mod process {
    use std::os::windows::ffi::OsStringExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SetForegroundWindow, ShowWindowAsync, SW_RESTORE,
    };

    /// A process id from an old report may belong to something else by now, so the program
    /// file and the start time have to match as well.
    pub fn is(pid: u32, program: &Path, started: i64) -> bool {
        if pid == 0 {
            return false;
        }
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut a, mut b, mut c) = (zero, zero, zero, zero);
        // SAFETY: the handle is checked and closed, the buffers outlive the calls.
        let known = unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return false;
            }
            let known = QueryFullProcessImageNameW(handle, 0, path.as_mut_ptr(), &mut length) != 0
                && GetProcessTimes(handle, &mut created, &mut a, &mut b, &mut c) != 0;
            CloseHandle(handle);
            known
        };
        let file = std::ffi::OsString::from_wide(&path[..length as usize]);
        let ticks = (i64::from(created.dwHighDateTime) << 32) | i64::from(created.dwLowDateTime);
        let at = ticks / 10_000_000 - 11_644_473_600;
        known
            && file.to_string_lossy().to_lowercase() == program.to_string_lossy().to_lowercase()
            && (at - started).abs() <= 120
    }

    pub fn focus(pid: u32) -> bool {
        struct Search {
            pid: u32,
            window: HWND,
        }
        unsafe extern "system" fn visit(window: HWND, search: LPARAM) -> i32 {
            // SAFETY: `search` points to the struct below for the whole enumeration.
            unsafe {
                let search = &mut *(search as *mut Search);
                let mut owner = 0;
                GetWindowThreadProcessId(window, &mut owner);
                if owner == search.pid
                    && IsWindowVisible(window) != 0
                    && GetWindowTextLengthW(window) > 0
                {
                    search.window = window;
                    return 0;
                }
                1
            }
        }
        let mut search = Search {
            pid,
            window: std::ptr::null_mut(),
        };
        // SAFETY: plain window calls on a handle found just now.
        unsafe {
            EnumWindows(Some(visit), &mut search as *mut Search as LPARAM);
            if search.window.is_null() {
                return false;
            }
            if IsIconic(search.window) != 0 {
                ShowWindowAsync(search.window, SW_RESTORE);
            }
            SetForegroundWindow(search.window) != 0
        }
    }
}

#[cfg(not(windows))]
mod process {
    pub fn is(_: u32, _: &std::path::Path, _: i64) -> bool {
        false
    }
    pub fn focus(_: u32) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(text: &str) -> String {
        sha256_hex(text.as_bytes())
    }
    use serde_json::json;
    const NOW: i64 = 1_800_000_000;

    fn profile() -> Profile {
        let key = hash("Claude11\0org-1");
        Profile {
            number: 11,
            instance: "Claude11".into(),
            identity: hash(&format!("Claude11\0{key}\0free@example.test")),
        }
    }
    fn report() -> Value {
        json!({
            "schema_version": 1, "source": "lugia-sseUsage", "instance": "Claude11", "status": "ready",
            "account_email": "Free@example.test", "account_key": hash("Claude11\0org-1"),
            "five_hour": {"percentage": 40, "observed_at": NOW - 60, "resets_at": NOW + 3600},
            "weekly": {"percentage": 20, "observed_at": NOW - 7200, "resets_at": NOW + 90_000},
            "heartbeat_at": NOW - 2, "started_at": NOW - 500, "pid": 42,
        })
    }

    #[test]
    fn shows_the_age_of_the_oldest_window() {
        let found = snapshot(&report(), None, &profile(), NOW).unwrap();
        assert_eq!(found.pid, 42);
        let quota = quota(&found, NOW).unwrap();
        assert_eq!(quota.tiers.len(), 2);
        assert_eq!(quota.queried_at, Some((NOW - 7200) * 1000));
    }

    #[test]
    fn a_heartbeat_does_not_make_an_ended_window_current() {
        let mut data = report();
        data["five_hour"]["observed_at"] = json!(NOW - 9000);
        data["five_hour"]["resets_at"] = json!(NOW - 10);
        let found = snapshot(&data, None, &profile(), NOW).unwrap();
        let quota = quota(&found, NOW).unwrap();
        assert_eq!(quota.tiers.len(), 1);
        assert_eq!(quota.tiers[0].name, TIER_SEVEN_DAY);
    }

    #[test]
    fn another_account_is_not_shown() {
        let mut data = report();
        data["account_email"] = json!("other@example.test");
        assert!(snapshot(&data, None, &profile(), NOW).is_err());
    }

    #[test]
    fn newer_history_of_the_same_account_is_used() {
        let history = json!({"version": 2, "samples": [
            {"t": (NOW - 30) * 1000, "org": "org-1", "u": {"fh": 55, "sd": 21}},
            {"t": (NOW - 10) * 1000, "org": "someone-else", "u": {"fh": 99, "sd": 99}},
        ]});
        let found = snapshot(&report(), Some(&history), &profile(), NOW).unwrap();
        assert_eq!(
            found.five,
            Some(Sample {
                used: 55.,
                at: NOW - 30,
                reset: Some(NOW + 3600)
            })
        );
        assert_eq!(found.week.unwrap().used, 21.);
    }

    #[test]
    fn a_reading_without_a_reset_expires() {
        let mut data = report();
        data["five_hour"]["resets_at"] = json!(null);
        data["weekly"] = json!({});
        let found = snapshot(&data, None, &profile(), NOW).unwrap();
        assert!(quota(&found, NOW).is_some());
        assert!(quota(&found, NOW + 1000).is_none());
    }

    #[test]
    fn only_known_profile_folders_are_accepted() {
        let config = |instance: &str| Config {
            root: std::env::temp_dir(),
            profiles: vec![Profile {
                instance: instance.into(),
                ..profile()
            }],
        };
        assert!(config("Main").valid() && config("Claude17").valid());
        assert!(!config("..\\other").valid() && !config("Claude").valid());
    }

    #[cfg(windows)]
    #[test]
    fn recognises_a_running_program_by_file_and_start_time() {
        let me = std::process::id();
        let program = std::env::current_exe().unwrap();
        let now = chrono::Utc::now().timestamp();
        assert!(!process::is(me, Path::new("C:/other.exe"), now));
        assert!(!process::is(me, &program, now - 1_000_000));
        assert!(!process::is(0, &program, now));
    }
}
