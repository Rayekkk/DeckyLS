// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! What the panel's calls do: the state it shows, and the changes of lsfg-vk's config file and of lsfg-vk itself.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use dk::plugin::{error, info, warn};
use dk::rpc::{fail, ok};
use dk::update::{Config, Updates};
use dk::{Error, json};
use serde_json::{Map, Value};

use crate::{config, games, install, status, text};

const MAX_MULTIPLIER: i64 = 8; // lsfg-vk has no limit; past 8x a handheld's base frame rate is too low to be worth it
const SWITCHES: [&str; 3] = [
    "performance_mode",
    "override_present_mode",
    "preserve_swapchain_image_count",
];
/// How long a health check that failed or found a problem is shown before lsfg-vk is asked again.
const HEALTH_RETRY: Duration = Duration::from_secs(60);
/// How long after its start, in seconds, a game may still be on its way to lsfg-vk (Proton, launchers).
const JOIN_TIME: f64 = 60.0;
const TOO_MANY: &str =
    "DeckyLS sets up to 8×. Choose Off or 2× to 8× first, then change the other settings.";
const INVALID: &str = "Invalid settings were rejected.";
const REPOSITORY: &str = "Rayekkk/DeckyLS";
/// Files every release keeps for the updaters of DeckyLS 1.x, which require them.
const LEGACY: [&str; 9] = [
    "lsfg_config.py",
    "lsfg_games.py",
    "lsfg_install.py",
    "lsfg_status.py",
    "dk_fs.py",
    "dk_net.py",
    "dk_process.py",
    "dk_rpc.py",
    "dk_update.py",
];

/// What lsfg-vk uses for a key a profile leaves out (lsfg-vk.dev/docs/configuration/configuration-options).
fn lsfg_defaults() -> [(&'static str, Value); 5] {
    [
        ("multiplier", json!(2)),
        ("flow_scale", json!(1.0)),
        ("performance_mode", json!(false)),
        ("override_present_mode", json!(true)),
        ("preserve_swapchain_image_count", json!(false)),
    ]
}

/// A value of conf.toml as the panel gets it.
fn to_json(value: &toml::Value) -> Value {
    match value {
        toml::Value::String(s) => json!(s),
        toml::Value::Integer(i) => json!(i),
        // shortcut: Python sent NaN/Infinity (invalid JSON the panel cannot read); null here
        toml::Value::Float(f) => {
            serde_json::Number::from_f64(*f).map_or(Value::Null, Value::Number)
        }
        toml::Value::Boolean(b) => json!(b),
        // shortcut: Python could not send a date at all (the call failed); its text here
        toml::Value::Datetime(d) => json!(d.to_string()),
        toml::Value::Array(items) => Value::Array(items.iter().map(to_json).collect()),
        toml::Value::Table(t) => {
            Value::Object(t.iter().map(|(k, v)| (k.clone(), to_json(v))).collect())
        }
    }
}

/// What lsfg-vk matches the game by: the App ID, which Steam gives to non-Steam games too. The executable only when
/// the game's profile already names it (made by hand, or by DeckyLS 1.x for non-Steam games), as lsfg-vk then uses
/// that one: in a new profile it would also match every other game with an executable of that name.
fn ids_of(appid: &str, exe: &str, data: Option<&toml::Table>) -> Vec<String> {
    let mut ids = vec![appid.to_owned(), exe.to_owned()];
    let named = data.is_some_and(|d| {
        config::find(d, &ids)
            .is_some_and(|i| config::profile_ids(config::profile(d, i)).contains(&ids[1]))
    });
    if exe.is_empty() || !named {
        ids.pop();
    }
    ids
}

/// `str(appid)`, when the panel's appid is a positive int (Python's `True` is one too).
fn running_game(appid: &Value) -> Option<String> {
    match appid {
        Value::Bool(true) => Some("True".into()),
        Value::Number(n) if !n.is_f64() => n.as_u64().filter(|n| *n > 0).map(|n| n.to_string()),
        _ => None,
    }
}

/// Game ids from the panel, or None when anything is off.
fn valid_ids(ids: &Value) -> Option<Vec<String>> {
    let list = ids.as_array()?;
    if !(1..=8).contains(&list.len()) {
        return None;
    }
    list.iter()
        .map(|i| {
            i.as_str()
                .filter(|s| (1..=128).contains(&s.chars().count()))
                .map(str::to_owned)
        })
        .collect()
}

/// The panel's settings for one game, checked and normalised, or None when anything is off.
fn settings(value: &Value) -> Option<Vec<(String, toml::Value)>> {
    let map = value.as_object()?;
    let wanted: HashSet<&str> = lsfg_defaults().iter().map(|(k, _)| *k).collect();
    if map.len() != wanted.len() || !map.keys().all(|k| wanted.contains(k.as_str())) {
        return None;
    }
    let multiplier = map["multiplier"]
        .as_number()
        .filter(|n| !n.is_f64())?
        .as_i64()?;
    let flow = map["flow_scale"].as_f64()?;
    if !(1..=MAX_MULTIPLIER).contains(&multiplier)
        || !flow.is_finite()
        || !(0.25..=1.0).contains(&flow)
    {
        return None;
    }
    if SWITCHES.iter().any(|k| !map[*k].is_boolean()) {
        return None;
    }
    // round(flow, 2): the closest two-decimal value, ties to even on the exact binary value as in Python
    let flow: f64 = format!("{flow:.2}").parse().expect("a number");
    Some(
        map.iter()
            .map(|(k, v)| {
                let v = match (k.as_str(), v) {
                    ("flow_scale", _) => toml::Value::Float(flow),
                    ("multiplier", _) => toml::Value::Integer(multiplier),
                    (_, v) => toml::Value::Boolean(v.as_bool().expect("checked above")),
                };
                (k.clone(), v)
            })
            .collect(),
    )
}

fn view(profile: &toml::Table) -> Value {
    let mut out: Map<String, Value> = lsfg_defaults()
        .into_iter()
        .map(|(k, v)| (k.to_owned(), profile.get(k).map_or(v, to_json)))
        .collect();
    out.insert(
        "name".into(),
        profile.get("name").map_or(json!(""), to_json),
    );
    out.insert("ids".into(), json!(config::profile_ids(profile)));
    Value::Object(out)
}

/// Every installed game with its settings (null = never set up), plus profiles that match no installed game
/// (made by hand or by another tool), so they can be set up before they are started. The panel sorts them.
fn library(games: &[games::Game], data: Option<&toml::Table>) -> Vec<Value> {
    let mut entries = vec![];
    let mut matched = HashSet::new();
    for game in games {
        let ids = ids_of(&game.appid.to_string(), &game.exe, data);
        let profile = data.and_then(|d| config::find(d, &ids));
        if let Some(index) = profile {
            matched.insert(index);
        }
        let settings = match (data, profile) {
            (Some(d), Some(i)) => view(config::profile(d, i)),
            _ => Value::Null,
        };
        entries.push(
            json!({"appid": game.appid, "name": game.name, "ids": ids, "settings": settings}),
        );
    }
    for (index, profile) in data
        .map(|d| config::all(d).enumerate().collect::<Vec<_>>())
        .unwrap_or_default()
    {
        let ids = config::profile_ids(profile);
        if !ids.is_empty() && !matched.contains(&index) && !config::is_placeholder(profile) {
            let name = match profile.get("name") {
                Some(name) if text::toml_truthy(name) => text::toml_text(name),
                _ => ids[0].clone(),
            };
            entries.push(json!({"appid": 0, "name": name, "ids": ids, "settings": view(profile)}));
        }
    }
    entries
}

/// Seconds since the epoch, as `status::Running::started` counts them.
fn now() -> f64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The joined profile of one game session: (profile, how it was identified), and when it was last looked for.
struct Joined {
    key: (String, u64),
    attached: Option<(String, String)>,
    checked: Instant,
    /// The journal was read up to here (seconds since the epoch), if it could be read at all.
    until: Option<f64>,
}

/// lsfg-vk's verdict on this program file (path, mtime).
struct Health {
    key: (String, SystemTime),
    value: Value,
    /// When the check failed to run or found a problem; lsfg-vk looks at more files than this program.
    failed: Option<Instant>,
}

/// The plugin's state between calls (`self` in Python).
pub struct Lsfg {
    home: PathBuf,
    plugin_dir: PathBuf,
    proc: PathBuf,
    version: String,
    config_path: PathBuf,
    manifest_path: PathBuf,
    pub updates: Updates,
    lock: tokio::sync::Mutex<()>,
    busy: RefCell<String>,
    /// The last failed change, shown in the panel until the next change succeeds.
    error: RefCell<String>,
    manifest: RefCell<Option<install::Manifest>>,
    /// The panel asks for the state every 5 s; these change rarely, so they are worked out only when needed.
    health: RefCell<Option<Health>>,
    joined: RefCell<Option<Joined>>,
    games: games::Installed,
    rivals: status::Rivals,
}

impl Lsfg {
    pub fn new(home: PathBuf, plugin_dir: PathBuf, settings_dir: &Path, proc: PathBuf) -> Self {
        let version = dk::plugin_version(&plugin_dir, env!("CARGO_PKG_VERSION"));
        let mut config = Config::new(REPOSITORY, "DeckyLS", "DeckyLS", &version, &home);
        config.package_name = Some("deckyls".into());
        config
            .required
            .extend(LEGACY.iter().map(|s| (*s).to_owned()));
        config.flags = Some(vec![]);
        Self {
            config_path: config::config_path(&home),
            manifest_path: settings_dir.join("installed.json"),
            updates: Updates::new(config),
            home,
            plugin_dir,
            proc,
            version,
            lock: tokio::sync::Mutex::new(()),
            busy: RefCell::default(),
            error: RefCell::default(),
            manifest: RefCell::default(),
            health: RefCell::default(),
            joined: RefCell::default(),
            games: games::Installed::default(),
            rivals: status::Rivals::default(),
        }
    }

    /// The list of installed files written again when it was lost, so lsfg-vk can still be updated and removed.
    fn recover(&self, releases: &[(&'static str, &str, &str)]) {
        if !self.manifest(|m| m.files.is_empty()) {
            return;
        }
        let Some((version, files)) = install::find_release(&self.home.join(".local"), releases)
        else {
            return;
        };
        match self.manifest(|m| m.save(version, files)) {
            Ok(()) => {
                self.error.borrow_mut().clear();
                info!(
                    "found lsfg-vk {version} installed without a list of its files; wrote the list again"
                );
            }
            Err(e) => error!("could not write the list of installed lsfg-vk files again: {e}"),
        }
    }

    /// The list of installed files, and no temp files of writes a kill cut short.
    pub fn start(&self) {
        let manifest = install::Manifest::open(self.manifest_path.clone());
        if !manifest.problem.is_empty() {
            *self.error.borrow_mut() = manifest.problem.clone();
            error!("{}", manifest.problem);
        }
        let config = dk::fs::realpath(&self.config_path); // a dotfiles link: the file is written where it points
        let mut folders: Vec<PathBuf> = manifest
            .files
            .iter()
            .map(PathBuf::from)
            .chain([config, self.manifest_path.clone()])
            .filter_map(|file| file.parent().map(Path::to_owned))
            .collect();
        folders.sort();
        folders.dedup();
        for folder in folders {
            if let Err(e) = dk::fs::sweep_temp(&folder) {
                warn!("could not look for leftover temp files: {e}");
            }
        }
        *self.manifest.borrow_mut() = Some(manifest);
        self.recover(install::RELEASES);
        let found = status::lossless_scaling(&self.home);
        // a file that cannot be read is reported by every state the panel gets
        let _ = self.load_config(found["dll"].as_str().unwrap_or_default());
    }

    fn manifest<T>(&self, f: impl FnOnce(&mut install::Manifest) -> T) -> T {
        f(self.manifest.borrow_mut().as_mut().expect("set in on_main"))
    }

    async fn healthcheck(&self) -> Value {
        let cli = install::find_cli(&self.home);
        let key = match cli.is_empty() {
            true => None,
            false => std::fs::metadata(&cli)
                .and_then(|m| m.modified())
                .ok()
                .map(|t| (cli.clone(), t)),
        };
        if let (Some(key), Some(known)) = (&key, &*self.health.borrow())
            && *key == known.key
            && known.failed.is_none_or(|at| at.elapsed() < HEALTH_RETRY)
        {
            return known.value.clone();
        }
        let value = install::healthcheck(&cli).await;
        *self.health.borrow_mut() = key.map(|key| Health {
            key,
            value: value.clone(),
            failed: (value["ok"] != true).then(Instant::now),
        });
        value
    }

    /// The profile lsfg-vk joined the game with: read from the journal until it has joined (at most every
    /// 10 s, each time only its new lines), then remembered for that game session.
    async fn attached(&self, appid: &str, started: f64) -> Option<(String, String)> {
        let key = (appid.to_owned(), started.to_bits());
        let known = self
            .joined
            .borrow()
            .as_ref()
            .filter(|j| j.key == key)
            .map(|j| (j.attached.clone(), j.checked, j.until));
        let until = known.as_ref().and_then(|(_, _, until)| *until);
        if let Some((attached, checked, _)) = known
            && (attached.is_some() || checked.elapsed().as_secs_f64() < 10.0)
        {
            return attached;
        }
        let now = now();
        let lines = status::journal_since(status::read_from(started, until, now)).await;
        let until = if lines.is_some() { Some(now) } else { until };
        let attached = status::attached_profile(&lines.unwrap_or_default());
        *self.joined.borrow_mut() = Some(Joined {
            key,
            attached: attached.clone(),
            checked: Instant::now(),
            until,
        });
        attached
    }

    /// conf.toml as it is on disk. An existing one is told first where Lossless Scaling (`dll`) is now, when it moved
    /// to a library lsfg-vk does not look in: the games would not start until the next change in the panel.
    fn load_config(&self, dll: &str) -> Result<toml::Table, Error> {
        let mut data = config::load(&self.config_path)?;
        // after a failed change the next one that succeeds writes it; trying every 5 s would fill the log
        if self.error.borrow().is_empty()
            && self.config_path.exists()
            && config::set_dll(&mut data, dll, &dk::steam::root(&self.home))
        {
            match config::save(&self.config_path, &mut data) {
                Ok(()) => {
                    info!("Lossless Scaling is in another Steam library; lsfg-vk's config names it")
                }
                Err(e) => self.save_failed(&e),
            }
        }
        Ok(data)
    }

    fn save_failed(&self, e: &Error) {
        *self.error.borrow_mut() = match e.is_os() {
            true => format!("Could not save lsfg-vk's config file: {}", e.shown()),
            false => e.message().to_owned(),
        };
        error!("saving the lsfg-vk config failed: {e}");
    }

    pub async fn state(&self, appid: &Value, name: &Value) -> Result<Value, Error> {
        let health = self.healthcheck().await;
        let (managed, managed_version) =
            self.manifest(|m| (!m.files.is_empty(), m.version.clone()));
        let home_ls = self.home.clone();
        let ls_status = dk::blocking(move || Ok(status::lossless_scaling(&home_ls))).await?;
        let config = self.load_config(ls_status["dll"].as_str().unwrap_or_default());
        let mut state = json!({
            "version": self.version,
            "home": self.home.to_string_lossy(), // the panel shows a downloaded update's path as ~/…
            "pinned": install::LSFG_VERSION,
            "lsfg": health,
            "managed": managed,
            "managed_version": managed_version,
            "busy": *self.busy.borrow(),
            "error": *self.error.borrow(),
            "lossless_scaling": ls_status,
            "rivals": self.rivals.find(&self.plugin_dir),
            "config_error": "",
            "games": [],
            "game": null,
        });
        let data = match config {
            Ok(data) => Some(data),
            Err(e) => {
                state["config_error"] = json!(e.message());
                None
            }
        };
        let fp16 = data
            .as_ref()
            .and_then(|d| d.get("global")?.get("allow_fp16"))
            .is_none_or(text::toml_truthy);
        state["allow_fp16"] = json!(fp16);
        state["games"] = json!(library(&self.games.get(&self.home).await?, data.as_ref()));
        if let Some(key) = running_game(appid) {
            let (k, proc) = (key.clone(), self.proc.clone());
            // a walk of /proc, off the event loop
            let running = dk::blocking(move || Ok(status::find_game(&k, &proc))).await?;
            let ids = ids_of(
                &key,
                running.as_ref().map_or("", |r| r.exe.as_str()),
                data.as_ref(),
            );
            let profile = data
                .as_ref()
                .and_then(|d| config::find(d, &ids).map(|i| config::profile(d, i)));
            // Only a game set to 2x or more needs to know whether lsfg-vk joined it; the others show "Off".
            let multiplier = match profile {
                Some(p) => p
                    .get("multiplier")
                    .cloned()
                    .unwrap_or(toml::Value::Integer(2)),
                None => toml::Value::Integer(1),
            };
            let started = running.as_ref().map_or(0.0, |r| r.started);
            let wanted = matches!(multiplier, toml::Value::Integer(m) if m > 1) && started != 0.0;
            let attached = match wanted {
                true => self.attached(&key, started).await,
                false => None,
            };
            // Proton and the game's launcher run before the game uses Vulkan, which is when lsfg-vk joins
            let starting =
                wanted && attached.is_none() && (0.0..JOIN_TIME).contains(&(now() - started));
            state["game"] = json!({
                "appid": appid,
                "name": text::json_text(name).chars().take(128).collect::<String>(),
                "ids": ids,
                "running": running.is_some(),
                "settings": profile.map_or(Value::Null, view),
                "attached": attached.map(|(profile, via)| json!({"profile": profile, "via": via})),
            });
            if starting {
                state["game"]["starting"] = json!(true);
            }
        }
        Ok(state)
    }

    /// The answer to a change: the new state, and the change's error when it failed.
    async fn reply(&self, appid: &Value, name: &Value, error: String) -> Result<Value, Error> {
        let state = self.state(appid, name).await?;
        Ok(match error.is_empty() {
            true => ok(Some(state)),
            false => fail(error, Some(state)),
        })
    }

    /// A change refused before it started: the reason stays in the panel (the boundary logs the refusal).
    async fn refuse(&self, why: &str, appid: &Value, name: &Value) -> Result<Value, Error> {
        *self.error.borrow_mut() = why.to_owned();
        self.reply(appid, name, why.to_owned()).await
    }

    /// Apply change(data) to the config file; answers with the state for the running game (appid, name).
    async fn change(
        &self,
        change: impl FnOnce(&mut toml::Table),
        what: String,
        appid: &Value,
        name: &Value,
    ) -> Result<Value, Error> {
        let err = {
            let _lock = self.lock.lock().await;
            let home = self.home.clone();
            let found = dk::blocking(move || Ok(status::lossless_scaling(&home))).await?;
            let saved = config::load(&self.config_path).and_then(|mut data| {
                change(&mut data);
                let dll = found["dll"].as_str().unwrap_or_default();
                config::set_dll(&mut data, dll, &dk::steam::root(&self.home));
                config::save(&self.config_path, &mut data)
            });
            match saved {
                Ok(()) => {
                    self.error.borrow_mut().clear();
                    info!("{what}");
                }
                Err(e) => self.save_failed(&e),
            }
            self.error.borrow().clone()
        };
        self.reply(appid, name, err).await
    }

    pub async fn set_profile(
        &self,
        ids: &Value,
        name: &Value,
        settings: &Value,
        appid: &Value,
        game: &Value,
    ) -> Result<Value, Error> {
        let clean = self::settings(settings);
        let (Some(ids), Some(name), Some(clean)) = (valid_ids(ids), name.as_str(), clean) else {
            let many = settings["multiplier"].as_i64() > Some(MAX_MULTIPLIER);
            let why = if many { TOO_MANY } else { INVALID };
            return self.refuse(why, appid, game).await;
        };
        let shown: String = name.trim().chars().take(128).collect();
        let name = if shown.is_empty() {
            ids[0].clone()
        } else {
            shown
        };
        let what = format!(
            "profile {}: {}",
            text::json_text(&json!(ids)),
            // the values written, as Python logged them (flow_scale rounded)
            text::json_text(&Value::Object(
                clean.iter().map(|(k, v)| (k.clone(), to_json(v))).collect()
            ))
        );
        self.change(
            |data| config::set_profile(data, &name, &ids, clean),
            what,
            appid,
            game,
        )
        .await
    }

    pub async fn set_fp16(
        &self,
        allowed: &Value,
        appid: &Value,
        game: &Value,
    ) -> Result<Value, Error> {
        let Some(allowed) = allowed.as_bool() else {
            return self.refuse(INVALID, appid, game).await;
        };
        let what = format!("allow_fp16 = {}", if allowed { "True" } else { "False" });
        let set = |data: &mut toml::Table| {
            config::set_global(data, "allow_fp16", toml::Value::Boolean(allowed))
        };
        self.change(set, what, appid, game).await
    }

    pub async fn remove_profile(
        &self,
        ids: &Value,
        appid: &Value,
        game: &Value,
    ) -> Result<Value, Error> {
        let Some(ids) = valid_ids(ids) else {
            return self.refuse(INVALID, appid, game).await;
        };
        let what = format!("profile {}: removed", text::json_text(&json!(ids)));
        self.change(|data| config::remove_ids(data, &ids), what, appid, game)
            .await
    }

    pub async fn reset_config(&self, appid: &Value, name: &Value) -> Result<Value, Error> {
        let err = {
            let _lock = self.lock.lock().await;
            match config::reset(&self.config_path) {
                Ok(backup) => {
                    self.error.borrow_mut().clear();
                    if let Some(backup) = backup {
                        info!("started a new lsfg-vk config; the old file is {backup}");
                    }
                }
                Err(e) => {
                    *self.error.borrow_mut() = match e.is_os() {
                        true => format!("Could not reset lsfg-vk's config file: {}", e.shown()),
                        false => e.message().to_owned(),
                    };
                    error!("resetting the lsfg-vk config failed: {e}");
                }
            }
            self.error.borrow().clone()
        };
        self.reply(appid, name, err).await
    }

    pub async fn install_lsfg(&self, appid: &Value, name: &Value) -> Result<Value, Error> {
        let _lock = self.lock.lock().await;
        let cli = install::find_cli(&self.home);
        if !cli.is_empty() && self.manifest(|m| m.files.is_empty()) {
            let why =
                "lsfg-vk is already installed by something else; DeckyLS uses that installation.";
            *self.error.borrow_mut() = why.to_owned();
            drop(_lock);
            return self.reply(appid, name, why.to_owned()).await;
        }
        *self.busy.borrow_mut() = "Downloading lsfg-vk…".into();
        self.error.borrow_mut().clear();
        let result = self.install_steps().await;
        self.busy.borrow_mut().clear();
        *self.health.borrow_mut() = None;
        let err = match result {
            Ok(()) => {
                self.error.borrow_mut().clear();
                String::new()
            }
            Err(e) if e.is_os() || e.name() == install::INSTALL_ERROR => {
                let msg = match e.is_os() {
                    true => format!("Could not install lsfg-vk: {}", e.shown()),
                    false => e.message().to_owned(),
                };
                *self.error.borrow_mut() = msg.clone();
                error!("installing lsfg-vk failed: {e}");
                msg
            }
            Err(e) => return Err(e),
        };
        drop(_lock);
        self.reply(appid, name, err).await
    }

    async fn install_steps(&self) -> Result<(), Error> {
        let archive = install::download().await?;
        *self.busy.borrow_mut() = "Installing lsfg-vk…".into();
        let prefix = self.home.join(".local");
        let planned = dk::blocking(move || install::plan(&archive, &prefix)).await?;
        self.place(&planned)
    }

    /// Put the planned files in place of the ones installed before.
    fn place(&self, files: &[install::Planned]) -> Result<(), Error> {
        // Recorded before the first write, so an interrupted install can still be finished or removed.
        let mut planned = self.manifest(|m| m.files.clone());
        for (path, _, _) in files {
            let path = path.to_string_lossy().into_owned();
            if !planned.contains(&path) {
                planned.push(path);
            }
        }
        self.manifest(|m| m.save(&m.version.clone(), planned.clone()))?;
        let written: Vec<String> = install::install(files)?
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let rest: Vec<String> = planned
            .into_iter()
            .filter(|p| !written.contains(p))
            .collect();
        let stale = install::uninstall(&rest);
        for (path, reason) in &stale {
            warn!("could not remove the old lsfg-vk file {path}: {reason}");
        }
        let kept: Vec<String> = written
            .iter()
            .cloned()
            .chain(stale.into_iter().map(|(p, _)| p))
            .collect();
        self.manifest(|m| m.save(install::LSFG_VERSION, kept))?;
        info!(
            "installed lsfg-vk {} ({} files)",
            install::LSFG_VERSION,
            written.len()
        );
        Ok(())
    }

    /// Remove the lsfg-vk files DeckyLS installed. The config file stays: it is the user's settings.
    pub async fn remove_lsfg(&self, appid: &Value, name: &Value) -> Result<Value, Error> {
        let err = {
            let _lock = self.lock.lock().await;
            let files = self.manifest(|m| m.files.clone());
            let failed = install::uninstall(&files);
            let result = match failed.first() {
                Some((path, reason)) => {
                    let paths = failed.iter().map(|(p, _)| p.clone()).collect();
                    self.manifest(|m| m.save(&m.version.clone(), paths))
                        .map(|()| {
                            // still recorded, so pressing the button again finishes the job
                            let base = path.rsplit('/').next().unwrap_or("");
                            *self.error.borrow_mut() = format!(
                                "Could not remove {} lsfg-vk file(s), such as {base}: {reason}",
                                failed.len()
                            );
                            error!(
                                "could not remove {} lsfg-vk file(s): {failed:?}",
                                failed.len()
                            );
                        })
                }
                None => self.manifest(install::Manifest::clear).map(|()| {
                    self.error.borrow_mut().clear();
                    info!("removed lsfg-vk ({} files)", files.len());
                }),
            };
            if let Err(e) = result {
                *self.error.borrow_mut() = format!("Could not remove lsfg-vk: {}", e.shown());
                error!("removing lsfg-vk failed: {e}");
            }
            *self.health.borrow_mut() = None;
            self.error.borrow().clone()
        };
        self.reply(appid, name, err).await
    }
}

#[cfg(test)]
pub mod tests;
