// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! What the panel's calls do: the state it shows, and the changes of lsfg-vk's config file and of lsfg-vk itself.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

use dk::fs::{Json, write_json};
use dk::plugin::{error, info, warn};
use dk::rpc::{fail, ok};
use dk::update::{Config, Updates};
use dk::{Error, json};
use serde::Deserialize;
use serde_json::Value;

use crate::config::{Model, Parked, Settings, Takes};
use crate::{config, games, install, shaders, status};

const MAX_MULTIPLIER: i64 = 8; // lsfg-vk has no limit; past 8x a handheld's base frame rate is too low to be worth it
/// How long a health check that failed or found a problem is shown before lsfg-vk is asked again, and how long a
/// conf.toml that could not be saved is left before the next try.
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

/// The game the panel shows: its App ID (0 = none) and its name.
pub type Shown = (i64, String);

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

fn valid_ids(ids: &[String]) -> bool {
    (1..=8).contains(&ids.len()) && ids.iter().all(|id| (1..=128).contains(&id.chars().count()))
}

/// The panel's settings with the flow scale rounded, or why they are refused.
fn checked(settings: Settings) -> Result<Settings, &'static str> {
    if settings.multiplier > MAX_MULTIPLIER {
        return Err(TOO_MANY);
    }
    if settings.multiplier < 1 || !(0.25..=1.0).contains(&settings.flow_scale) {
        return Err(INVALID);
    }
    // through text: the nearest two-decimal value, as DeckyLS 1.x rounded
    let flow_scale = format!("{:.2}", settings.flow_scale);
    Ok(Settings {
        flow_scale: flow_scale.parse().expect("a number"),
        ..settings
    })
}

/// A profile as the panel gets it. `lsfg4`: lsfg-vk takes LSFG 4.0 for a profile that names no model.
fn view(profile: &toml::Table, lsfg4: bool) -> Value {
    let mut out = json!(Settings::of(profile));
    if lsfg4 && !profile.contains_key("model") {
        out["model"] = json!(Model::Lsfg4);
    }
    out["name"] = json!(config::profile_name(profile));
    out["ids"] = json!(config::profile_ids(profile));
    out
}

/// Every installed game with its settings (null = never set up), plus profiles that match no installed game
/// (made by hand or by another tool), so they can be set up before they are started. The panel sorts them.
fn library(games: &[games::Game], data: Option<&toml::Table>, lsfg4: bool) -> Vec<Value> {
    let mut entries = vec![];
    let mut matched = HashSet::new();
    for game in games {
        let ids = ids_of(&game.appid.to_string(), &game.exe, data);
        let profile = data.and_then(|d| config::find(d, &ids));
        if let Some(index) = profile {
            matched.insert(index);
        }
        let settings = match (data, profile) {
            (Some(d), Some(i)) => view(config::profile(d, i), lsfg4),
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
            let name = match config::profile_name(profile) {
                "" => &ids[0],
                name => name,
            };
            let settings = view(profile, lsfg4);
            entries.push(json!({"appid": 0, "name": name, "ids": ids, "settings": settings}));
        }
    }
    entries
}

/// Whether both are the same as text: a `nan` in the user's file is not equal to itself.
fn same(a: &impl std::fmt::Debug, b: &impl std::fmt::Debug) -> bool {
    format!("{a:?}") == format!("{b:?}")
}

/// Seconds since the epoch, as `status::Running::started` counts them.
fn now() -> f64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The joined profile of one game session, and when it was last looked for.
struct Joined {
    key: (String, u64),
    attached: Option<status::Attached>,
    checked: Instant,
    /// The journal was read up to here (seconds since the epoch), if it could be read at all.
    until: Option<f64>,
}

/// lsfg-vk's verdict on this program file (path, mtime).
struct Health {
    key: (String, SystemTime),
    verdict: Option<install::Verdict>,
    /// When the check failed to run or found a problem; lsfg-vk looks at more files than this program.
    failed: Option<Instant>,
}

/// The plugin's state between calls.
pub struct Lsfg {
    home: PathBuf,
    plugin_dir: PathBuf,
    proc: PathBuf,
    version: String,
    config_path: PathBuf,
    manifest_path: PathBuf,
    parked_path: PathBuf,
    pub updates: Updates,
    lock: tokio::sync::Mutex<()>,
    busy: RefCell<String>,
    /// The last failed change, shown in the panel until the next change succeeds.
    error: RefCell<String>,
    /// When conf.toml could not be made to fit the installed lsfg-vk.
    unfit: Cell<Option<Instant>>,
    manifest: RefCell<Option<install::Manifest>>,
    /// As in parked.json.
    parked: RefCell<Parked>,
    /// The panel asks for the state every 5 s; these change rarely, so they are worked out only when needed.
    health: RefCell<Option<Health>>,
    joined: RefCell<Option<Joined>>,
    games: games::Installed,
    rivals: status::Rivals,
    shaders: shaders::Shaders,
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
            parked_path: settings_dir.join("parked.json"),
            updates: Updates::new(config),
            home,
            plugin_dir,
            proc,
            version,
            lock: tokio::sync::Mutex::new(()),
            busy: RefCell::default(),
            error: RefCell::default(),
            unfit: Cell::default(),
            manifest: RefCell::default(),
            parked: RefCell::default(),
            health: RefCell::default(),
            joined: RefCell::default(),
            games: games::Installed::default(),
            rivals: status::Rivals::default(),
            shaders: shaders::Shaders::default(),
        }
    }

    /// The list of installed files written again when it was lost, so lsfg-vk can still be updated and removed, or
    /// its version when an install was cut short and one release is there whole.
    fn recover(&self, releases: &[(&'static str, &str, &str)]) {
        let (known, listed) = self.manifest(|m| (m.version.clone(), m.files.clone()));
        if !known.is_empty() && !listed.is_empty() {
            return;
        }
        let Some((version, found)) = install::find_release(&self.home.join(".local"), releases)
        else {
            return;
        };
        if version.is_empty() && !listed.is_empty() {
            return;
        }
        if install::has_new_keys(version) == Some(true)
            && let Err(e) = self.refit(Takes::NEW, true)
        {
            return error!("could not finish installing lsfg-vk {version}: {e}");
        }
        let files = if listed.is_empty() { found } else { listed };
        match self.manifest(|m| m.save(version, files)) {
            Ok(()) => {
                self.error.borrow_mut().clear();
                info!(
                    "found lsfg-vk {version} installed without a complete list of its files; wrote the list again"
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
        self.open_parked();
        self.recover(install::RELEASES);
        let found = status::lossless_scaling(&self.home);
        // a file that cannot be read is reported by every state the panel gets
        let _ = self.load_config(&found.dll);
    }

    fn open_parked(&self) {
        let validate = |v: &Value| dk::json::require_object(v);
        let options = Json {
            validate: Some(&validate),
            ..Default::default()
        };
        let read = dk::fs::read_json(&self.parked_path, json!({}), &options).unwrap_or_else(|e| {
            error!("the settings kept out of lsfg-vk's config cannot be read: {e}");
            json!({})
        });
        let entries = read.as_object().into_iter().flatten();
        *self.parked.borrow_mut() = entries
            .filter_map(|(key, v)| Some((key.clone(), toml::Table::deserialize(v).ok()?)))
            .collect();
    }

    fn save_parked(&self, parked: Parked) -> Result<(), Error> {
        if !same(&*self.parked.borrow(), &parked) {
            write_json(&self.parked_path, &json!(parked), &Json::default())?;
            *self.parked.borrow_mut() = parked;
        }
        Ok(())
    }

    fn manifest<T>(&self, f: impl FnOnce(&mut install::Manifest) -> T) -> T {
        f(self.manifest.borrow_mut().as_mut().expect("set in on_main"))
    }

    async fn healthcheck(&self) -> Option<install::Verdict> {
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
            return known.verdict.clone();
        }
        let verdict = install::healthcheck(&cli).await;
        *self.health.borrow_mut() = key.map(|key| Health {
            key,
            verdict: verdict.clone(),
            failed: verdict.as_ref().is_none_or(|v| !v.ok).then(Instant::now),
        });
        verdict
    }

    /// The profile lsfg-vk joined the game with: read from the journal until it has joined (at most every
    /// 10 s, each time only its new lines), then remembered for that game session.
    async fn attached(&self, appid: &str, started: f64) -> Option<status::Attached> {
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

    /// Which versions of lsfg-vk have to take conf.toml now; `None` when somebody else's does not say its version. With
    /// none installed, or DeckyLS's own cut short between two releases, it is all of them: any may come next.
    fn takes(&self) -> Option<Takes> {
        let managed = self.manifest(|m| (!m.files.is_empty()).then(|| m.version.clone()));
        let none = managed.is_none() && install::find_cli(&self.home).is_empty();
        if none || managed.as_deref() == Some("") {
            return Some(Takes::BOTH);
        }
        let health = self.health.borrow();
        let said = health.as_ref().and_then(|h| h.verdict.as_ref());
        let said = said.map(|verdict| verdict.version.clone());
        // both count: somebody may have unpacked another release over DeckyLS's
        let new: Vec<bool> = [managed, said]
            .into_iter()
            .flatten()
            .filter_map(|version| install::has_new_keys(&version))
            .collect();
        (!new.is_empty()).then(|| Takes {
            old: new.contains(&false),
            new: new.contains(&true),
        })
    }

    /// Whether the DLL lsfg-vk uses has LSFG 4.0: the one conf.toml names, else the one found (`dll`).
    fn lsfg4(&self, data: &toml::Table, dll: &str) -> bool {
        let named = data["global"].get("dll").and_then(|v| v.as_str());
        self.shaders.lsfg4(Path::new(named.unwrap_or(dll)))
    }

    /// Make data, as read from conf.toml, one that `takes` can use, with `change` made in it, and save it when that
    /// makes a difference. An existing file is also told where Lossless Scaling (`dll`) is now, when it moved to a
    /// library lsfg-vk does not look in: the games would not start until the next change in the panel. Says whether
    /// it saved; after a failure data is what it was.
    fn edit(
        &self,
        data: &mut toml::Table,
        takes: Option<Takes>,
        fill: bool,
        dll: &str,
        change: Option<impl FnOnce(&mut toml::Table)>,
    ) -> Result<bool, Error> {
        let mut new = data.clone();
        let mut parked = self.parked.borrow().clone();
        if takes.is_some() {
            config::unpark(&mut new, &parked);
        }
        let asked = change.is_some();
        if let Some(change) = change {
            change(&mut new);
        }
        let moved = config::set_dll(&mut new, dll, &dk::steam::root(&self.home));
        if let Some(takes) = takes {
            let lsfg4 = self.lsfg4(&new, dll);
            parked = config::park(&mut new, takes, lsfg4, fill);
        }
        let fits = same(data, &new) && same(&*self.parked.borrow(), &parked);
        if !asked && (fits || !self.config_path.exists()) {
            return Ok(false);
        }
        // what the file is about to lose is on disk first, so a kill between the writes loses no choice
        let mut both = self.parked.borrow().clone();
        for (key, keys) in &parked {
            both.entry(key.clone()).or_default().extend(keys.clone());
        }
        self.save_parked(both)?;
        config::save(&self.config_path, &mut new)?;
        self.save_parked(parked)?;
        if !asked && moved {
            info!("Lossless Scaling is in another Steam library; lsfg-vk's config names it");
        } else if !asked {
            info!("lsfg-vk's config now fits the installed lsfg-vk and Lossless Scaling");
        }
        *data = new;
        Ok(true)
    }

    /// Make conf.toml fit `takes`. One that cannot be read or written back is left: no lsfg-vk takes it either.
    fn refit(&self, takes: Takes, fill: bool) -> Result<(), Error> {
        let found = status::lossless_scaling(&self.home);
        let unchanged = None::<fn(&mut toml::Table)>;
        let done = config::load(&self.config_path)
            .and_then(|mut data| self.edit(&mut data, Some(takes), fill, &found.dll, unchanged));
        match done {
            Err(e) if e.is_os() => Err(e),
            Err(e) => {
                warn!("lsfg-vk's config is left as it is: {e}");
                Ok(())
            }
            Ok(_) => Ok(()),
        }
    }

    /// conf.toml, made to fit the installed lsfg-vk first, with what the user chose in it even where lsfg-vk cannot
    /// take that now.
    fn load_config(&self, dll: &str) -> Result<toml::Table, Error> {
        let mut data = config::load(&self.config_path)?;
        // after a failure not again every 5 s, which would fill the log
        let waits = |at: Instant| at.elapsed() < HEALTH_RETRY && !self.error.borrow().is_empty();
        if !self.unfit.get().is_some_and(waits) {
            let unchanged = None::<fn(&mut toml::Table)>;
            match self.edit(&mut data, self.takes(), false, dll, unchanged) {
                Ok(saved) => {
                    if self.unfit.take().is_some() && saved {
                        self.error.borrow_mut().clear();
                    }
                }
                Err(e) => {
                    self.unfit.set(Some(Instant::now()));
                    self.save_failed(&e);
                }
            }
        }
        config::unpark(&mut data, &self.parked.borrow());
        Ok(data)
    }

    fn save_failed(&self, e: &Error) {
        *self.error.borrow_mut() = match e.is_os() {
            true => format!("Could not save lsfg-vk's config file: {}", e.shown()),
            false => e.message().to_owned(),
        };
        error!("saving the lsfg-vk config failed: {e}");
    }

    pub async fn get_state(self: Rc<Self>, shown: Shown) -> Result<Value, Error> {
        Ok(ok(Some(self.state(&shown).await?)))
    }

    async fn state(&self, shown: &Shown) -> Result<Value, Error> {
        let health = self.healthcheck().await;
        let (managed, managed_version) =
            self.manifest(|m| (!m.files.is_empty(), m.version.clone()));
        let home_ls = self.home.clone();
        let ls_status = dk::blocking(move || Ok(status::lossless_scaling(&home_ls))).await?;
        let config = self.load_config(&ls_status.dll);
        let mut state = json!({
            "version": self.version,
            "home": self.home.to_string_lossy(), // the panel shows a downloaded update's path as ~/…
            "pinned": install::LSFG_VERSION,
            "lsfg": health,
            "managed": managed,
            "managed_version": managed_version,
            "busy": *self.busy.borrow(),
            "error": *self.error.borrow(),
            "lossless_scaling": &ls_status,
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
        let new_keys = self.takes() == Some(Takes::NEW);
        let lsfg4 = new_keys && data.as_ref().is_some_and(|d| self.lsfg4(d, &ls_status.dll));
        state["new_keys"] = json!(new_keys);
        state["lsfg4"] = json!(lsfg4);
        state["allow_fp16"] = json!(data.as_ref().is_none_or(config::allows_fp16));
        state["games"] = json!(library(
            &self.games.get(&self.home).await?,
            data.as_ref(),
            lsfg4
        ));
        let (appid, name) = shown;
        if *appid > 0 {
            let key = appid.to_string();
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
            let on = profile.is_some_and(|p| Settings::of(p).multiplier > 1);
            let started = running.as_ref().map_or(0.0, |r| r.started);
            let wanted = on && started != 0.0;
            let attached = match wanted {
                true => self.attached(&key, started).await,
                false => None,
            };
            // Proton and the game's launcher run before the game uses Vulkan, which is when lsfg-vk joins
            let starting =
                wanted && attached.is_none() && (0.0..JOIN_TIME).contains(&(now() - started));
            state["game"] = json!({
                "appid": appid,
                "name": name.chars().take(128).collect::<String>(),
                "ids": ids,
                "running": running.is_some(),
                "settings": profile.map_or(Value::Null, |p| view(p, lsfg4)),
                "attached": attached,
            });
            if starting {
                state["game"]["starting"] = json!(true);
            }
        }
        Ok(state)
    }

    /// The answer to a change: the new state, and the change's error when it failed.
    async fn reply(&self, shown: &Shown, error: String) -> Result<Value, Error> {
        let state = self.state(shown).await?;
        Ok(match error.is_empty() {
            true => ok(Some(state)),
            false => fail(error, Some(state)),
        })
    }

    /// A change refused before it started: the reason stays in the panel (the boundary logs the refusal).
    async fn refuse(&self, why: &str, shown: &Shown) -> Result<Value, Error> {
        *self.error.borrow_mut() = why.to_owned();
        self.reply(shown, why.to_owned()).await
    }

    /// Apply change(data) to the config file; answers with the state for the game shown.
    async fn change(
        &self,
        change: impl FnOnce(&mut toml::Table),
        what: String,
        shown: &Shown,
    ) -> Result<Value, Error> {
        let err = {
            let _lock = self.lock.lock().await;
            let home = self.home.clone();
            let found = dk::blocking(move || Ok(status::lossless_scaling(&home))).await?;
            let saved = config::load(&self.config_path).and_then(|mut data| {
                self.edit(&mut data, self.takes(), false, &found.dll, Some(change))
            });
            match saved {
                Ok(_) => {
                    self.error.borrow_mut().clear();
                    info!("{what}");
                }
                Err(e) => self.save_failed(&e),
            }
            self.error.borrow().clone()
        };
        self.reply(shown, err).await
    }

    pub async fn set_profile(
        self: Rc<Self>,
        (ids, name, settings, appid, game): (Vec<String>, String, Settings, i64, String),
    ) -> Result<Value, Error> {
        let shown = (appid, game);
        let settings = match checked(settings) {
            Ok(settings) if valid_ids(&ids) => settings,
            Ok(_) => return self.refuse(INVALID, &shown).await,
            Err(why) => return self.refuse(why, &shown).await,
        };
        let name: String = name.trim().chars().take(128).collect();
        let name = if name.is_empty() { &ids[0] } else { &name };
        let what = format!("profile {ids:?}: {}", json!(settings));
        let new_keys = self.takes() == Some(Takes::NEW);
        let set = |data: &mut toml::Table| {
            config::set_profile(data, name, &ids, settings);
            if new_keys {
                config::set_image(data, &ids, settings);
            }
        };
        self.change(set, what, &shown).await
    }

    pub async fn set_fp16(
        self: Rc<Self>,
        (allowed, appid, game): (bool, i64, String),
    ) -> Result<Value, Error> {
        let set = |data: &mut toml::Table| {
            config::set_global(data, "allow_fp16", toml::Value::Boolean(allowed))
        };
        self.change(set, format!("allow_fp16 = {allowed}"), &(appid, game))
            .await
    }

    pub async fn remove_profile(
        self: Rc<Self>,
        (ids, appid, game): (Vec<String>, i64, String),
    ) -> Result<Value, Error> {
        let shown = (appid, game);
        if !valid_ids(&ids) {
            return self.refuse(INVALID, &shown).await;
        }
        let what = format!("profile {ids:?}: removed");
        self.change(|data| config::remove_ids(data, &ids), what, &shown)
            .await
    }

    pub async fn reset_config(self: Rc<Self>, shown: Shown) -> Result<Value, Error> {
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
        self.reply(&shown, err).await
    }

    pub async fn install_lsfg(self: Rc<Self>, shown: Shown) -> Result<Value, Error> {
        let _lock = self.lock.lock().await;
        let cli = install::find_cli(&self.home);
        if !cli.is_empty() && self.manifest(|m| m.files.is_empty()) {
            let why =
                "lsfg-vk is already installed by something else; DeckyLS uses that installation.";
            *self.error.borrow_mut() = why.to_owned();
            drop(_lock);
            return self.reply(&shown, why.to_owned()).await;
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
                self.recover(install::RELEASES); // nothing may have been replaced yet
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
        self.reply(&shown, err).await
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
        // Until the end conf.toml is one that both the old files and the new ones take.
        let old = self.takes().is_none_or(|takes| takes.old);
        self.refit(Takes { old, new: true }, false)?;
        // Recorded before the first write, so an interrupted install can still be finished or removed.
        let mut planned = self.manifest(|m| m.files.clone());
        for (path, _, _) in files {
            let path = path.to_string_lossy().into_owned();
            if !planned.contains(&path) {
                planned.push(path);
            }
        }
        self.manifest(|m| m.save("", planned.clone()))?;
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
        self.refit(Takes::NEW, true)?;
        self.manifest(|m| m.save(install::LSFG_VERSION, kept))?;
        info!(
            "installed lsfg-vk {} ({} files)",
            install::LSFG_VERSION,
            written.len()
        );
        Ok(())
    }

    /// Remove the lsfg-vk files DeckyLS installed. The config file stays: it is the user's settings.
    pub async fn remove_lsfg(self: Rc<Self>, shown: Shown) -> Result<Value, Error> {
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
        self.reply(&shown, err).await
    }
}

#[cfg(test)]
pub mod tests;
