// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! DeckyLS - Lossless Scaling frame generation (official lsfg-vk 2.0) for the game you are playing.
//!
//! lsfg-vk is a Vulkan layer that picks its profile by Steam App ID or executable and reloads its config file in
//! running games. So DeckyLS only installs lsfg-vk and edits that file: no launch options, no environment variables.
//! Answers and files are those of DeckyLS 1.x (Python), so settings and the panel carry over; the differences on
//! purpose are in tests/diff/README.md.

mod config;
mod games;
mod install;
mod status;
mod text;

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use dk::plugin::{Plugin, error, info, warn};
use dk::rpc::{Boundary, Methods, Ready, fail, ok};
use dk::update::{Config, Updates};
use dk::{Error, json};
use serde_json::{Map, Value};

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
struct Lsfg {
    home: PathBuf,
    plugin_dir: PathBuf,
    proc: PathBuf,
    version: String,
    config_path: PathBuf,
    manifest_path: PathBuf,
    updates: Updates,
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
    fn new(home: PathBuf, plugin_dir: PathBuf, settings_dir: &Path, proc: PathBuf) -> Self {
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
    fn start(&self) {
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

    async fn state(&self, appid: &Value, name: &Value) -> Result<Value, Error> {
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

    async fn reset_config(&self, appid: &Value, name: &Value) -> Result<Value, Error> {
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

    async fn install_lsfg(&self, appid: &Value, name: &Value) -> Result<Value, Error> {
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
    async fn remove_lsfg(&self, appid: &Value, name: &Value) -> Result<Value, Error> {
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

fn plugin(lsfg: Rc<Lsfg>, ready: Ready) -> Plugin {
    let rpc = Boundary::new(Some(ready.clone())).log_fails(true);
    let opt = |name: &'static str, default: Value| (name, default);
    let (a, n, g) = (
        opt("appid", json!(0)),
        opt("name", json!("")),
        opt("game_name", json!("")),
    );
    let (s1, s2, s3, s4, s5, s6, s7, s8, s9, s10, s11) = (
        lsfg.clone(),
        lsfg.clone(),
        lsfg.clone(),
        lsfg.clone(),
        lsfg.clone(),
        lsfg.clone(),
        lsfg.clone(),
        lsfg.clone(),
        lsfg.clone(),
        lsfg.clone(),
        lsfg,
    );
    Plugin::new()
        .rpc(
            &rpc,
            "get_state",
            &[],
            &[a.clone(), n.clone()],
            move |[appid, name]| {
                let s = s1.clone();
                async move { Ok(ok(Some(s.state(&appid, &name).await?))) }
            },
        )
        .rpc(
            &rpc,
            "set_profile",
            &["ids", "name", "settings"],
            &[a.clone(), g.clone()],
            move |[ids, name, settings, appid, game]| {
                let s = s2.clone();
                async move {
                    let clean = self::settings(&settings);
                    let (Some(ids), Some(name), Some(clean)) =
                        (valid_ids(&ids), name.as_str(), clean)
                    else {
                        let many = settings["multiplier"].as_i64() > Some(MAX_MULTIPLIER);
                        let why = if many { TOO_MANY } else { INVALID };
                        return s.refuse(why, &appid, &game).await;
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
                    s.change(
                        |data| config::set_profile(data, &name, &ids, clean),
                        what,
                        &appid,
                        &game,
                    )
                    .await
                }
            },
        )
        .rpc(
            &rpc,
            "set_fp16",
            &["allowed"],
            &[a.clone(), g.clone()],
            move |[allowed, appid, game]| {
                let s = s3.clone();
                async move {
                    let Some(allowed) = allowed.as_bool() else {
                        return s.refuse(INVALID, &appid, &game).await;
                    };
                    let what = format!("allow_fp16 = {}", if allowed { "True" } else { "False" });
                    let set = |data: &mut toml::Table| {
                        config::set_global(data, "allow_fp16", toml::Value::Boolean(allowed))
                    };
                    s.change(set, what, &appid, &game).await
                }
            },
        )
        .rpc(
            &rpc,
            "remove_profile",
            &["ids"],
            &[a.clone(), g],
            move |[ids, appid, game]| {
                let s = s4.clone();
                async move {
                    let Some(ids) = valid_ids(&ids) else {
                        return s.refuse(INVALID, &appid, &game).await;
                    };
                    let what = format!("profile {}: removed", text::json_text(&json!(ids)));
                    s.change(|data| config::remove_ids(data, &ids), what, &appid, &game)
                        .await
                }
            },
        )
        .rpc(
            &rpc,
            "reset_config",
            &[],
            &[a.clone(), n.clone()],
            move |[appid, name]| {
                let s = s5.clone();
                async move { s.reset_config(&appid, &name).await }
            },
        )
        .rpc(
            &rpc,
            "install_lsfg",
            &[],
            &[a.clone(), n.clone()],
            move |[appid, name]| {
                let s = s6.clone();
                async move { s.install_lsfg(&appid, &name).await }
            },
        )
        .rpc(&rpc, "remove_lsfg", &[], &[a, n], move |[appid, name]| {
            let s = s7.clone();
            async move { s.remove_lsfg(&appid, &name).await }
        })
        .rpc(&rpc, "check_for_updates", &[], &[], move |[]| {
            let s = s8.clone();
            async move { Ok(s.updates.check(true).await) }
        })
        .rpc(
            &rpc,
            "perform_update",
            &["expected_version"],
            &[],
            move |[expected]| {
                let s = s9.clone();
                let expected = expected.as_str().unwrap_or_default().to_owned();
                async move { Ok(s.updates.download(&expected).await) }
            },
        )
        .on_main(move || async move {
            s10.start();
            ready.set(); // even after a failure: the calls then answer with an error instead of hanging
        })
        // Nothing else runs in the background; close() never waits for the network.
        .on_unload(move || async move { s11.updates.close() })
        // Decky runs this on every plugin update too (uninstall + install), so lsfg-vk stays; "Remove lsfg-vk"
        // in the panel is the full cleanup.
        .on_uninstall(|| async { info!("uninstall/update: leaving lsfg-vk installed") })
}

fn main() {
    // without these folders every path would be relative to wherever the process was started
    let folders = (
        dk::user_home(),
        dk::plugin::plugin_dir(),
        dk::plugin::settings_dir(),
    );
    let (Ok(home), Some(plugin_dir), Some(settings_dir)) = folders else {
        eprintln!(
            "DeckyLS cannot start: Decky did not say where the home, plugin and settings folders are"
        );
        std::process::exit(1);
    };
    let lsfg = Lsfg::new(home, plugin_dir, &settings_dir, PathBuf::from("/proc"));
    plugin(Rc::new(lsfg), Ready::new()).run()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use dk::fs::fault;

    /// A folder of its own for each test, removed afterwards.
    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new() -> Self {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("deckyls-test-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub(crate) fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn set_up() -> (TempDir, Plugin) {
        let (dir, _, plugin) = parts();
        (dir, plugin)
    }

    fn parts() -> (TempDir, Rc<Lsfg>, Plugin) {
        let dir = TempDir::new();
        for folder in ["home", "plugins/DeckyLS", "settings", "proc"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        std::fs::write(
            dir.join("plugins/DeckyLS/plugin.json"),
            r#"{"version": "9.9.9"}"#,
        )
        .unwrap();
        let lsfg = Lsfg::new(
            dir.join("home"),
            dir.join("plugins/DeckyLS"),
            &dir.join("settings"),
            dir.join("proc"),
        );
        let ready = Ready::new();
        lsfg.start();
        ready.set();
        let lsfg = Rc::new(lsfg);
        (dir, lsfg.clone(), plugin(lsfg, ready))
    }

    /// Every file below `folder`, by relative path.
    fn files_in(folder: &Path) -> Vec<(String, Vec<u8>)> {
        let mut found = vec![];
        let mut left = vec![folder.to_owned()];
        while let Some(dir) = left.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                match entry.path() {
                    path if path.is_dir() => left.push(path),
                    path => found.push((
                        path.strip_prefix(folder)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                        std::fs::read(&path).unwrap(),
                    )),
                }
            }
        }
        found.sort();
        found
    }

    #[test]
    fn a_full_disk_keeps_the_config_and_says_so() {
        let (dir, plugin) = set_up();
        let set = |multiplier: i64| {
            vec![
                json!(["10"]),
                json!("Game"),
                settings_json(json!(multiplier), json!(1)),
            ]
        };
        assert_eq!(plugin.call("set_profile", set(2)).unwrap()["ok"], true);
        assert_eq!(plugin.call("set_profile", set(3)).unwrap()["ok"], true); // the user's file has its backup now
        let before = files_in(&dir.0);
        fault::fail_after_bytes(0, fault::ENOSPC);
        let answer = plugin.call("set_profile", set(4)).unwrap();
        fault::clear();
        assert_eq!(answer["ok"], false);
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .starts_with("Could not save lsfg-vk's config file: "),
            "{answer}"
        );
        assert_eq!(answer["state"]["games"][0]["settings"]["multiplier"], 3);
        assert_eq!(files_in(&dir.0), before);
    }

    #[test]
    fn a_failed_save_says_so_though_another_change_succeeds_before_its_answer() {
        let (_dir, lsfg, _plugin) = parts();
        let change = |apply: fn(&mut toml::Table)| {
            let lsfg = lsfg.clone();
            async move {
                let (appid, name) = (json!(0), json!(""));
                lsfg.change(apply, String::new(), &appid, &name).await
            }
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        fault::fail_after_bytes(0, fault::ENOSPC);
        // the second change runs while the first one reads the state for its answer
        let (failed, saved) = tokio::task::LocalSet::new().block_on(&rt, async {
            let failed = tokio::task::spawn_local(change(|_| ()));
            let saved = tokio::task::spawn_local(change(|_| fault::clear()));
            (
                failed.await.unwrap().unwrap(),
                saved.await.unwrap().unwrap(),
            )
        });
        assert_eq!(saved["ok"], true);
        assert_eq!(*lsfg.error.borrow(), "");
        assert_eq!(failed["ok"], false, "{failed}");
    }

    #[test]
    fn a_kill_at_any_step_leaves_a_whole_config_and_no_temp_files_after_a_restart() {
        let save = |lsfg: &Lsfg, multiplier: i64| {
            let mut data = config::load(&lsfg.config_path).unwrap();
            let settings = vec![("multiplier".to_owned(), toml::Value::Integer(multiplier))];
            config::set_profile(&mut data, "Game", &["10".to_owned()], settings);
            config::save(&lsfg.config_path, &mut data)
        };
        let (_dir, lsfg, _plugin) = parts();
        save(&lsfg, 2).unwrap();
        fault::record();
        save(&lsfg, 3).unwrap();
        let steps = fault::steps().len();
        assert!(steps > 1);
        for step in 0..steps {
            let (dir, lsfg, _plugin) = parts();
            save(&lsfg, 2).unwrap();
            fault::kill_at_step(step);
            let _ = save(&lsfg, 3);
            fault::clear();
            lsfg.start();
            let data = config::load(&lsfg.config_path).unwrap();
            let multiplier = config::profile(&data, 0)["multiplier"].as_integer();
            assert!(matches!(multiplier, Some(2 | 3)), "step {step}");
            let left = files_in(&dir.0);
            assert!(
                !left.iter().any(|(name, _)| name.ends_with(".tmp")),
                "step {step}: {left:?}"
            );
        }
    }

    #[test]
    fn an_install_killed_at_any_step_can_be_removed_whole() {
        let planned = |dir: &TempDir| -> Vec<install::Planned> {
            ["bin/lsfg-vk-cli", "lib/liblsfg.so", "share/a/b.json"]
                .iter()
                .map(|name| {
                    (
                        dir.join("home/.local").join(name),
                        name.as_bytes().to_vec(),
                        0o755,
                    )
                })
                .collect()
        };
        let (dir, lsfg, _plugin) = parts();
        fault::record();
        lsfg.place(&planned(&dir)).unwrap();
        let steps = fault::steps().len();
        fault::clear();
        assert_eq!(files_in(&dir.join("home")).len(), 3);
        for step in 0..steps {
            let (dir, lsfg, plugin) = parts();
            fault::kill_at_step(step);
            let _ = lsfg.place(&planned(&dir));
            fault::clear();
            lsfg.start();
            assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
            assert_eq!(files_in(&dir.join("home")), vec![], "step {step}");
        }
    }

    #[test]
    fn a_lost_list_of_installed_files_is_written_again_for_our_release_only() {
        let (dir, lsfg, plugin) = parts();
        let local = dir.join("home/.local");
        for name in ["bin/lsfg-vk-cli", "lib/liblsfg-vk-layer.so", "bin/other"] {
            std::fs::create_dir_all(local.join(name).parent().unwrap()).unwrap();
            std::fs::write(local.join(name), name).unwrap();
        }
        let managed = || plugin.call("get_state", vec![]).unwrap()["state"]["managed"] == true;
        lsfg.recover(install::RELEASES); // someone else's build
        assert!(!managed());

        // the list is damaged and so is one of the two programs
        std::fs::write(dir.join("settings/installed.json"), "[]").unwrap();
        lsfg.start();
        assert!(!lsfg.error.borrow().is_empty());
        let layer = dk::fs::sha256(b"lib/liblsfg-vk-layer.so");
        lsfg.recover(&[
            ("2.0.0", "bin/lsfg-vk-cli", "0"),
            ("2.0.0", "lib/liblsfg-vk-layer.so", &layer),
        ]);
        assert!(managed());
        assert_eq!(*lsfg.error.borrow(), "");
        lsfg.start(); // it is on disk
        assert!(managed());
        assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
        assert_eq!(
            files_in(&local),
            vec![("bin/other".to_owned(), b"bin/other".to_vec())]
        );
    }

    /// A check that could not run is asked again after a minute; until then the panel's polls do not repeat it.
    #[cfg(unix)]
    #[test]
    fn a_failed_health_check_is_not_kept() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let (dir, lsfg, plugin) = parts();
        let cli = dir.join("home/.local/bin/lsfg-vk-cli");
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        let shell = dir.join("sh");
        std::fs::write(
            &cli,
            format!("#!{}\necho did not find any issues\n", shell.display()),
        )
        .unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let healthy = || plugin.call("get_state", vec![]).unwrap()["state"]["lsfg"]["ok"] == true;
        assert!(!healthy()); // its interpreter is missing
        symlink("/bin/sh", &shell).unwrap();
        assert!(!healthy());
        let long_ago = Instant::now().checked_sub(HEALTH_RETRY).unwrap();
        lsfg.health.borrow_mut().as_mut().unwrap().failed = Some(long_ago);
        assert!(healthy());
        std::fs::remove_file(&shell).unwrap();
        assert!(healthy()); // an answer is kept as long as the program is the same
    }

    /// lsfg-vk looks at other files than its program too, so a problem can go away while the program stays.
    #[cfg(unix)]
    #[test]
    fn a_problem_the_health_check_found_is_looked_at_again() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, lsfg, plugin) = parts();
        let cli = dir.join("home/.local/bin/lsfg-vk-cli");
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        let report = dir.join("report");
        std::fs::write(&report, "Old files were found.").unwrap();
        std::fs::write(&cli, format!("#!/bin/sh\ncat '{}'\n", report.display())).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let healthy = || plugin.call("get_state", vec![]).unwrap()["state"]["lsfg"]["ok"] == true;
        assert!(!healthy());
        std::fs::write(&report, "did not find any issues").unwrap();
        assert!(!healthy());
        let long_ago = Instant::now().checked_sub(HEALTH_RETRY).unwrap();
        if let Some(failed) = &mut lsfg.health.borrow_mut().as_mut().unwrap().failed {
            *failed = long_ago;
        }
        assert!(healthy());
    }

    fn settings_json(multiplier: Value, flow: Value) -> Value {
        json!({"multiplier": multiplier, "flow_scale": flow, "performance_mode": false,
               "override_present_mode": true, "preserve_swapchain_image_count": false})
    }

    #[test]
    fn settings_are_checked_and_flow_rounded_like_python() {
        let clean = settings(&settings_json(json!(3), json!(0.755))).unwrap();
        assert_eq!(clean[1], ("flow_scale".into(), toml::Value::Float(0.76)));
        assert_eq!(
            settings(&settings_json(json!(3), json!(0.125 + 0.5))).unwrap()[1].1,
            toml::Value::Float(0.62)
        );
        assert_eq!(
            settings(&settings_json(json!(1), json!(1))).unwrap()[1].1,
            toml::Value::Float(1.0)
        );
        assert!(settings(&settings_json(json!(9), json!(1))).is_none());
        assert!(settings(&settings_json(json!(2.0), json!(1))).is_none());
        assert!(settings(&settings_json(json!(true), json!(1))).is_none());
        assert!(settings(&settings_json(json!(2), json!(0.2))).is_none());
        let mut extra = settings_json(json!(2), json!(1));
        extra["x"] = json!(1);
        assert!(settings(&extra).is_none());
        let mut other = settings_json(json!(2), json!(1));
        other.as_object_mut().unwrap().remove("performance_mode");
        assert!(settings(&other).is_none());
        other["x"] = json!(true);
        assert!(settings(&other).is_none());
        assert_eq!(
            valid_ids(&json!(["1", "a.exe"])),
            Some(vec!["1".into(), "a.exe".into()])
        );
        assert_eq!(valid_ids(&json!([])), None);
        assert_eq!(valid_ids(&json!([""])), None);
        assert_eq!(valid_ids(&json!([1])), None);
        assert_eq!(running_game(&json!(true)), Some("True".into()));
        assert_eq!(running_game(&json!(5.0)), None);
        assert_eq!(running_game(&json!(0)), None);
        assert_eq!(running_game(&json!(-1)), None);
    }

    #[test]
    fn the_panels_calls_change_conf_toml() {
        let (dir, plugin) = set_up();
        let state = plugin.call("get_state", vec![]).unwrap();
        assert_eq!(state["ok"], true);
        assert_eq!(state["state"]["version"], "9.9.9");
        assert_eq!(state["state"]["lsfg"], Value::Null);
        assert_eq!(state["state"]["allow_fp16"], true);
        let answer = plugin
            .call(
                "set_profile",
                vec![
                    json!(["10"]),
                    json!("  Game  "),
                    settings_json(json!(3), json!(0.5)),
                ],
            )
            .unwrap();
        assert_eq!(answer["ok"], true, "{answer}");
        let conf = std::fs::read_to_string(dir.join("home/.config/lsfg-vk/conf.toml")).unwrap();
        assert!(
            conf.contains(
                "name = \"Game\"\nactive_in = \"10\"\nmultiplier = 3\nflow_scale = 0.5\n"
            ),
            "{conf}"
        );
        let games = &answer["state"]["games"];
        assert_eq!(games[0]["name"], "Game");
        assert_eq!(games[0]["settings"]["multiplier"], 3);
        // 10x from lsfg-vk's own settings window, sent back with another setting changed
        let many = vec![
            json!(["10"]),
            json!("Game"),
            settings_json(json!(10), json!(1)),
        ];
        let refused = plugin.call("set_profile", many).unwrap();
        assert_eq!(refused["error"], TOO_MANY);
        let refused = plugin.call("set_fp16", vec![json!("no")]).unwrap();
        assert_eq!(
            (refused["ok"].clone(), refused["error"].clone()),
            (json!(false), json!(INVALID))
        );
        assert_eq!(refused["state"]["error"], INVALID);
        let answer = plugin
            .call("set_fp16", vec![json!(false), json!(10), json!("Game")])
            .unwrap();
        assert_eq!(answer["state"]["allow_fp16"], false);
        assert_eq!(answer["state"]["error"], "");
        assert_eq!(answer["state"]["game"]["ids"], json!(["10"]));
        assert_eq!(answer["state"]["game"]["running"], false);
        let answer = plugin.call("remove_profile", vec![json!(["10"])]).unwrap();
        assert_eq!(answer["state"]["games"], json!([]));
        let conf = std::fs::read_to_string(dir.join("home/.config/lsfg-vk/conf.toml")).unwrap();
        assert!(conf.contains("deckyls-no-game"));
        std::fs::write(dir.join("home/.config/lsfg-vk/conf.toml"), "version = 1\n").unwrap();
        let answer = plugin.call("set_fp16", vec![json!(true)]).unwrap();
        assert_eq!(answer["ok"], false);
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .contains("not an lsfg-vk 2 configuration")
        );
        let answer = plugin.call("reset_config", vec![]).unwrap();
        assert_eq!(answer["ok"], true);
        assert!(
            dir.join("home/.config/lsfg-vk/conf.toml.bak-deckyls")
                .exists()
        );
        let answer = plugin.call("remove_lsfg", vec![]).unwrap();
        assert_eq!(answer["ok"], true);
        let wrong = plugin.call("set_profile", vec![]).unwrap();
        assert_eq!(
            wrong["error"],
            "Unexpected error (TypeError). Details are in the Decky log."
        );
    }

    #[test]
    fn a_profile_without_an_installed_game_is_listed_too() {
        let (dir, plugin) = set_up();
        let conf = dir.join("home/.config/lsfg-vk/conf.toml");
        std::fs::create_dir_all(conf.parent().unwrap()).unwrap();
        std::fs::write(
            &conf,
            "version = 2\n[[profile]]\nname = ''\nactive_in = ['77', 'x.exe']\nmultiplier = 4\n[[profile]]\n\
             name = 5\nactive_in = '78'\n",
        )
        .unwrap();
        let state = plugin
            .call("get_state", vec![json!(77), json!(["a"])])
            .unwrap()["state"]
            .clone();
        assert_eq!(
            state["games"],
            json!([
                {"appid": 0, "name": "77", "ids": ["77", "x.exe"], "settings": {"multiplier": 4, "flow_scale": 1.0,
                 "performance_mode": false, "override_present_mode": true, "preserve_swapchain_image_count": false,
                 "name": "", "ids": ["77", "x.exe"]}},
                {"appid": 0, "name": "5", "ids": ["78"], "settings": {"multiplier": 2, "flow_scale": 1.0,
                 "performance_mode": false, "override_present_mode": true, "preserve_swapchain_image_count": false,
                 "name": 5, "ids": ["78"]}},
            ])
        );
        assert_eq!(state["game"]["name"], "['a']");
        assert_eq!(state["game"]["attached"], Value::Null);
    }

    #[test]
    fn shortcuts_to_one_executable_have_their_own_settings() {
        let (dir, plugin) = set_up();
        let fake = dk::steam::fake::FakeSteam::new();
        let (a, b) = ("2147483649", "2147483650");
        fake.shortcut("42", 0x8000_0001, "A", "/a/launcher.exe");
        fake.shortcut("42", 0x8000_0002, "B", "/b/launcher.exe");
        let steam = dk::steam::root(&dir.join("home"));
        std::fs::create_dir_all(steam.parent().unwrap()).unwrap();
        std::fs::rename(&fake.root, &steam).unwrap();
        let state = || plugin.call("get_state", vec![]).unwrap()["state"]["games"].clone();
        let ids = state()[0]["ids"].clone();
        let set = vec![ids, json!("A"), settings_json(json!(2), json!(1))];
        assert_eq!(plugin.call("set_profile", set).unwrap()["ok"], true);
        let games = state();
        assert_eq!(games[0]["settings"]["multiplier"], 2);
        assert_eq!(games[1]["settings"], Value::Null);

        // a profile that names the executable, as 1.x wrote them, is the one lsfg-vk uses
        let conf = dir.join("home/.config/lsfg-vk/conf.toml");
        let text =
            "version = 2\n[[profile]]\nname = 'A'\nactive_in = ['2147483649', 'launcher.exe']\n";
        std::fs::write(&conf, text).unwrap();
        let games = state();
        assert_eq!(games[0]["ids"], json!([a, "launcher.exe"]));
        assert_eq!(games[1]["ids"], json!([b, "launcher.exe"]));
        let off = plugin
            .call("remove_profile", vec![games[0]["ids"].clone()])
            .unwrap();
        assert_eq!(off["state"]["games"][1]["settings"], Value::Null);
        assert!(!std::fs::read_to_string(&conf).unwrap().contains("launcher"));
    }

    #[cfg(unix)]
    #[test]
    fn a_running_steam_game_shows_the_profile_made_for_its_executable() {
        let (dir, plugin) = set_up();
        let conf = dir.join("home/.config/lsfg-vk/conf.toml");
        std::fs::create_dir_all(conf.parent().unwrap()).unwrap();
        let text =
            "version = 2\n[[profile]]\nname = 'Mine'\nactive_in = 'Game.exe'\nmultiplier = 3\n";
        std::fs::write(&conf, text).unwrap();
        let process = dir.join("proc/7");
        std::fs::create_dir_all(&process).unwrap();
        let argv = "/s/reaper\0SteamLaunch\0AppId=620\0--\0proton\0/g/Game.exe\0";
        std::fs::write(process.join("cmdline"), argv).unwrap();
        let state = |appid: i64| {
            plugin
                .call("get_state", vec![json!(appid), json!("G")])
                .unwrap()["state"]["game"]
                .clone()
        };
        assert_eq!(state(620)["settings"]["multiplier"], 3);
        assert_eq!(state(620)["ids"], json!(["620", "Game.exe"]));
        assert_eq!(state(621)["settings"], Value::Null);
    }

    #[test]
    fn a_game_that_just_started_is_not_yet_one_lsfg_vk_missed() {
        let (dir, plugin) = set_up();
        let set = |multiplier: i64| {
            let settings = settings_json(json!(multiplier), json!(1));
            let args = vec![json!(["620"]), json!("G"), settings];
            assert_eq!(plugin.call("set_profile", args).unwrap()["ok"], true);
        };
        let process = dir.join("proc/7");
        std::fs::create_dir_all(&process).unwrap();
        let argv = "/s/reaper\0SteamLaunch\0AppId=620\0--\0/g/game\0";
        std::fs::write(process.join("cmdline"), argv).unwrap();
        let stat = format!("7 (reaper) S {}0 20", "1 ".repeat(18));
        std::fs::write(process.join("stat"), stat).unwrap();
        let starting = |seconds_ago: f64| {
            let epoch = SystemTime::UNIX_EPOCH.elapsed().unwrap().as_secs_f64();
            let boot = format!("btime {}\n", (epoch - seconds_ago) as i64);
            std::fs::write(dir.join("proc/stat"), boot).unwrap();
            let state = plugin.call("get_state", vec![json!(620), json!("G")]);
            state.unwrap()["state"]["game"]["starting"] == true
        };
        set(2);
        assert!(starting(5.0));
        assert!(!starting(90.0));
        assert!(!starting(-30.0), "the clock was set back");
        set(1);
        assert!(!starting(5.0), "off: nothing to wait for");
        set(2);
        std::fs::remove_file(process.join("stat")).unwrap();
        assert!(!starting(5.0), "start time unknown");
    }

    /// The journal is not asked again for a game lsfg-vk joined, nor within 10 s of the last look.
    #[test]
    fn what_the_journal_said_is_kept_for_that_game_session() {
        let (dir, lsfg, plugin) = parts();
        let settings = settings_json(json!(2), json!(1));
        plugin
            .call("set_profile", vec![json!(["620"]), json!("G"), settings])
            .unwrap();
        let process = dir.join("proc/7");
        std::fs::create_dir_all(&process).unwrap();
        let argv = "/s/reaper\0SteamLaunch\0AppId=620\0--\0/g/game\0";
        std::fs::write(process.join("cmdline"), argv).unwrap();
        let stat = format!("7 (reaper) S {}0 20", "1 ".repeat(18));
        std::fs::write(process.join("stat"), stat).unwrap();
        let boot = now().trunc() - 90.0; // recent, or the PC's whole journal would be read
        std::fs::write(dir.join("proc/stat"), format!("btime {boot}\n")).unwrap();
        let joined = Some(("G".to_owned(), "Steam App ID".to_owned()));
        // what a state shows as joined, and whether it looked in the journal, for what was remembered before
        let state = |appid: &str, attached: &Option<(String, String)>, ago: u64| {
            let checked = Instant::now()
                .checked_sub(Duration::from_secs(ago))
                .unwrap();
            *lsfg.joined.borrow_mut() = Some(Joined {
                key: (appid.to_owned(), boot.to_bits()),
                attached: attached.clone(),
                checked,
                until: None,
            });
            let state = plugin.call("get_state", vec![json!(620), json!("G")]);
            let shown = state.unwrap()["state"]["game"]["attached"].clone();
            let looked = lsfg.joined.borrow().as_ref().unwrap().checked != checked;
            (shown, looked)
        };
        let shown = json!({"profile": "G", "via": "Steam App ID"});
        assert_eq!(state("620", &joined, 60), (shown, false));
        assert_eq!(state("620", &None, 2), (Value::Null, false));
        assert_eq!(state("620", &None, 60), (Value::Null, true));
        assert_eq!(state("10", &joined, 2), (Value::Null, true), "another game");
    }

    /// A build from a package manager or another plugin is used as it is, never replaced.
    #[test]
    fn somebody_elses_lsfg_vk_is_not_installed_over() {
        let (dir, _, plugin) = parts();
        let cli = dir.join("home/.local/bin/lsfg-vk-cli");
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        std::fs::write(&cli, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&cli, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        for method in ["install_lsfg", "remove_lsfg"] {
            let answer = plugin.call(method, vec![]).unwrap();
            assert_eq!(answer["ok"], method == "remove_lsfg", "{answer}");
            assert_eq!(answer["state"]["managed"], false);
            assert_eq!(std::fs::read(&cli).unwrap(), b"#!/bin/sh\n");
        }
        assert_eq!(files_in(&dir.join("home")).len(), 1);
    }

    /// Moved in Steam after the games were set up: no change in the panel follows, so the next state or start has to
    /// write the new place.
    #[test]
    fn lossless_scaling_moved_to_another_library_is_followed_by_itself() {
        let (dir, lsfg, plugin) = parts();
        let steam = dk::steam::root(&dir.join("home"));
        let main = steam.join("steamapps/common/Lossless Scaling");
        let card = dir.join("card/steamapps/common/Lossless Scaling");
        std::fs::create_dir_all(&main).unwrap();
        std::fs::create_dir_all(&card).unwrap();
        let path = dir.join("card").to_string_lossy().replace('\\', "\\\\");
        let text = format!("\"libraryfolders\" {{ \"0\" {{ \"path\" \"{path}\" }} }}");
        std::fs::write(steam.join("steamapps/libraryfolders.vdf"), text).unwrap();
        let conf = dir.join("home/.config/lsfg-vk/conf.toml");
        let named = || {
            let data = config::load(&conf).unwrap();
            let dll = data["global"].get("dll")?.as_str().map(PathBuf::from)?;
            Some(dk::fs::realpath(&dll))
        };
        let state = || plugin.call("get_state", vec![]).unwrap()["state"].clone();
        let (at_home, on_card) = (main.join("lsfg-vk.dll"), card.join("lsfg-vk.dll"));
        std::fs::write(&on_card, "").unwrap();
        state();
        assert!(!conf.exists(), "no config file is made only for this");
        std::fs::rename(&on_card, &at_home).unwrap();
        plugin.call("set_fp16", vec![json!(true)]).unwrap();
        assert_eq!(named(), None);
        let before = std::fs::read(&conf).unwrap();

        // a write that fails is reported, and not tried again every 5 s
        std::fs::rename(&at_home, &on_card).unwrap();
        fault::fail_after_bytes(0, fault::ENOSPC);
        let error = state()["error"].as_str().unwrap().to_owned();
        fault::clear();
        assert!(
            error.starts_with("Could not save lsfg-vk's config file: "),
            "{error}"
        );
        assert_eq!(state()["error"], error.as_str());
        assert_eq!(std::fs::read(&conf).unwrap(), before);
        lsfg.error.borrow_mut().clear();

        assert_eq!(state()["error"], "");
        assert_eq!(named(), Some(dk::fs::realpath(&on_card)));
        std::fs::rename(&on_card, &at_home).unwrap();
        lsfg.start();
        assert_eq!(named(), Some(dk::fs::realpath(&at_home)));
    }

    /// lsfg-vk looks for Lossless Scaling in the home folder's library only.
    #[test]
    fn lossless_scaling_in_another_library_is_named_in_the_config() {
        let (dir, plugin) = set_up();
        let card = dir.join("card");
        let folder = card.join("steamapps/common/Lossless Scaling");
        std::fs::create_dir_all(&folder).unwrap();
        let dll = folder.join("lsfg-vk.dll");
        std::fs::write(&dll, "").unwrap();
        let steam = dk::steam::root(&dir.join("home"));
        std::fs::create_dir_all(steam.join("steamapps")).unwrap();
        let libraries = |path: &Path| {
            let path = path.to_string_lossy().replace('\\', "\\\\");
            let text = format!("\"libraryfolders\" {{ \"0\" {{ \"path\" \"{path}\" }} }}");
            std::fs::write(steam.join("steamapps/libraryfolders.vdf"), text).unwrap();
        };
        libraries(&card);
        let named = || {
            let data = config::load(&dir.join("home/.config/lsfg-vk/conf.toml")).unwrap();
            data["global"]
                .get("dll")
                .and_then(|v| v.as_str().map(PathBuf::from))
        };
        let save = || {
            let answer = plugin.call("set_fp16", vec![json!(true)]).unwrap();
            assert_eq!(answer["ok"], true, "{answer}");
        };
        save();
        assert_eq!(
            named().as_deref().map(dk::fs::realpath),
            Some(dk::fs::realpath(&dll))
        );

        // moved to the home library: the path that is gone is replaced
        let home = steam.join("steamapps/common/Lossless Scaling");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::rename(&dll, home.join("lsfg-vk.dll")).unwrap();
        std::fs::remove_dir(&folder).unwrap();
        save();
        assert_eq!(named(), Some(home.join("lsfg-vk.dll")));

        // a path of the user's own stays; nothing is added where lsfg-vk finds it by itself
        let conf = dir.join("home/.config/lsfg-vk/conf.toml");
        std::fs::write(&conf, "version = 2\n[global]\ndll = '/mine/lsfg.dll'\n").unwrap();
        save();
        assert_eq!(named(), Some("/mine/lsfg.dll".into()));
        std::fs::remove_file(&conf).unwrap();
        save();
        assert_eq!(named(), None);
    }

    #[test]
    fn a_damaged_list_of_installed_files_is_shown() {
        let dir = TempDir::new();
        std::fs::write(dir.join("installed.json"), "[]").unwrap();
        let lsfg = Lsfg::new(dir.join("home"), dir.join("p"), &dir.0, dir.join("proc"));
        lsfg.start();
        assert!(
            lsfg.error
                .borrow()
                .starts_with("DeckyLS's list of installed lsfg-vk files cannot be read")
        );
        assert_eq!(lsfg.version, env!("CARGO_PKG_VERSION"));
    }
}
