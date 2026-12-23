// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! lsfg-vk's ~/.config/lsfg-vk/conf.toml: read it, change one game's profile, write it back.
//!
//! lsfg-vk watches the file and reloads it in running games, so a write takes effect within a second.
//! Profiles and keys DeckyLS does not manage are written back unchanged, except what the installed lsfg-vk would refuse
//! ([`park`]) and a missing model ([`name_model`]); comments are not (the parser drops them),
//! so the user's own file is copied once to conf.toml.bak-deckyls before the first write. The file is written as
//! DeckyLS 1.x wrote it (only a very small or large number may look different), and never in a form that reads back
//! differently.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dk::Error;
use dk::fs::{Content, WriteOptions, write_atomic};
use serde::{Deserialize, Serialize};
use toml::{Table, Value};

pub const VERSION: i64 = 2;
/// How errors name the file: never its full path, which has the user's name.
pub const SHOWN: &str = "~/.config/lsfg-vk/conf.toml";
pub const BACKUP_SUFFIX: &str = ".bak-deckyls";
const RESET_HINT: &str =
    "Press Reset config file to start a new one; the old file is kept next to it.";
/// lsfg-vk rejects a file without profiles; this one stands in when no game has one and matches nothing.
pub const PLACEHOLDER_ID: &str = "deckyls-no-game";
/// The error for a file DeckyLS cannot use or write; its text is for the panel.
pub const CONFIG_ERROR: &str = "Config";

/// The keys lsfg-vk 2.1 added to a profile. An older one refuses the whole file for any of them.
const NEW_KEYS: [&str; 3] = ["model", "color_space", "transfer_function"];
pub const LSFG_3: &str = "lsfg-3.1";
/// Never `lsfg-4.0`, see [`Model::Lsfg4`]. A profile without `model` means the same to lsfg-vk.
pub const LSFG_4: &str = "default";

/// Which versions of lsfg-vk have to take conf.toml: older than 2.1, 2.1 and newer, or both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Takes {
    pub old: bool,
    pub new: bool,
}

impl Takes {
    pub const NEW: Self = Self {
        old: false,
        new: true,
    };
    pub const BOTH: Self = Self {
        old: true,
        new: true,
    };
}

/// What a profile asks for that the installed lsfg-vk or Lossless Scaling does not take, by its [`parked_keys`]: kept
/// out of conf.toml, and put back when it can be.
pub type Parked = BTreeMap<String, Table>;

/// The frame generation model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
pub enum Model {
    /// Written as `default`: lsfg-vk then takes 4.0 when the DLL has it and 3.1 when not. `lsfg-4.0` without its
    /// shaders freezes the game, and Steam can change the DLL at any time.
    #[serde(rename = "lsfg-4.0")]
    Lsfg4,
    #[default]
    #[serde(rename = "lsfg-3.1")]
    Lsfg3,
}

/// The colors a game sends to the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Hdr {
    /// Neither key, which is lsfg-vk's default: a file without HDR stays as it was before 2.1.
    #[default]
    Off,
    Scrgb,
    Hdr10,
    /// Any other pair, written by hand; it stays as it is.
    Custom,
}

impl Hdr {
    fn of(profile: &Table) -> Self {
        let key = |key| match profile.get(key) {
            None => "srgb".to_owned(),
            Some(value) => value.as_str().unwrap_or_default().to_ascii_lowercase(),
        };
        match (
            key("color_space").as_str(),
            key("transfer_function").as_str(),
        ) {
            ("srgb", "srgb") => Self::Off,
            ("scrgb", "linear") => Self::Scrgb,
            ("hdr10", "pq") => Self::Hdr10,
            _ => Self::Custom,
        }
    }

    fn write(self, profile: &mut Table) {
        let (space, transfer) = match self {
            Self::Custom => return,
            Self::Off => {
                profile.remove("color_space");
                profile.remove("transfer_function");
                return;
            }
            Self::Scrgb => ("scrgb", "linear"),
            Self::Hdr10 => ("hdr10", "pq"),
        };
        profile.insert("color_space".into(), space.into());
        profile.insert("transfer_function".into(), transfer.into());
    }
}

/// One game's settings, named and ordered as in its profile.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub multiplier: i64,
    pub flow_scale: f64,
    pub performance_mode: bool,
    pub override_present_mode: bool,
    pub preserve_swapchain_image_count: bool,
    #[serde(default)]
    pub model: Model,
    #[serde(default)]
    pub hdr: Hdr,
}

impl Default for Settings {
    /// What lsfg-vk uses for a key a profile leaves out (lsfg-vk.dev/docs/configuration/configuration-options).
    fn default() -> Self {
        Self {
            multiplier: 2,
            flow_scale: 1.0,
            performance_mode: false,
            override_present_mode: true,
            preserve_swapchain_image_count: false,
            model: Model::default(),
            hdr: Hdr::default(),
        }
    }
}

impl Settings {
    /// A profile's settings, key by key, as lsfg-vk reads them; a value of a type it refuses counts as left out, and so
    /// does a flow scale of nan or inf, which JSON cannot hold.
    pub fn of(profile: &Table) -> Self {
        let default = Self::default();
        let switch = |key, default| switch(profile, key).unwrap_or(default);
        // `as i64` of a number past i64 would give the nearest one; i64::MAX as f64 is already one too many
        let whole = |f: f64| f.fract() == 0.0 && (i64::MIN as f64..i64::MAX as f64).contains(&f);
        let multiplier = match profile.get("multiplier") {
            Some(Value::Integer(n)) => *n,
            Some(Value::Float(f)) if whole(*f) => *f as i64,
            Some(Value::Boolean(on)) => i64::from(*on),
            _ => default.multiplier,
        };
        let flow_scale = match profile.get("flow_scale") {
            Some(Value::Float(flow)) if flow.is_finite() => *flow,
            Some(Value::Integer(flow)) => *flow as f64,
            _ => default.flow_scale,
        };
        Self {
            multiplier,
            flow_scale,
            performance_mode: switch("performance_mode", default.performance_mode),
            override_present_mode: switch("override_present_mode", default.override_present_mode),
            preserve_swapchain_image_count: switch(
                "preserve_swapchain_image_count",
                default.preserve_swapchain_image_count,
            ),
            model: match model(profile).as_deref() {
                Some("lsfg-4.0" | "default") => Model::Lsfg4,
                _ => Model::Lsfg3,
            },
            hdr: Hdr::of(profile),
        }
    }
}

/// A switch as lsfg-vk reads it, which takes a whole number too; `None` for one left out or of another type.
fn switch(table: &Table, key: &str) -> Option<bool> {
    match table.get(key)? {
        Value::Boolean(on) => Some(*on),
        Value::Integer(n) => Some(*n != 0),
        _ => None,
    }
}

/// The model a profile names, as lsfg-vk reads it: in any case.
fn model(profile: &Table) -> Option<String> {
    Some(profile.get("model")?.as_str()?.to_ascii_lowercase())
}

fn config_error(message: impl Into<String>) -> Error {
    Error::new(CONFIG_ERROR, message)
}

pub fn config_path(home: &Path) -> PathBuf {
    home.join(".config").join("lsfg-vk").join("conf.toml")
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut text = path.as_os_str().to_owned();
    text.push(suffix);
    PathBuf::from(text)
}

fn empty() -> Table {
    let mut data = Table::new();
    data.insert("version".into(), Value::Integer(VERSION));
    data.insert("global".into(), Value::Table(Table::new()));
    data.insert("profile".into(), Value::Array(vec![]));
    data
}

/// The parser's message, then where.
fn parse_error(text: &str, e: &toml::de::Error) -> String {
    let message = e.message().trim_end_matches('\n').to_owned();
    match e.span() {
        Some(span) => {
            let before = &text[..span.start.min(text.len())];
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            format!("{message} (at line {line}, column {column})")
        }
        None => message,
    }
}

// deliberate: no random-data test of its own; those of `read` reach it with the same text
fn parse(text: &str) -> Result<Table, String> {
    toml::from_str::<Table>(text).map_err(|e| parse_error(text, &e))
}

/// The parsed file, or an empty lsfg-vk 2 configuration when there is none yet.
pub fn load(path: &Path) -> Result<Table, Error> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(empty()),
        Err(e) => return Err(unreadable(&Error::from(e).shown())),
    };
    read(&bytes)
}

/// The content of conf.toml, checked as [`load`] checks it.
fn read(bytes: &[u8]) -> Result<Table, Error> {
    let text = std::str::from_utf8(bytes).map_err(|e| {
        let before = &bytes[..e.valid_up_to()];
        let line = before.iter().filter(|b| **b == b'\n').count() + 1;
        unreadable(&format!("it is not plain UTF-8 text, see line {line}"))
    })?;
    let mut data = parse(text).map_err(|e| unreadable(&e))?;
    let version = data.get("version");
    let current = matches!(version, Some(Value::Integer(VERSION)))
        || matches!(version, Some(Value::Float(f)) if *f == VERSION as f64);
    if !current {
        let shown = match version {
            None => "it gives no version".to_owned(),
            Some(v) => format!("version = {}", value(v).unwrap_or_else(|_| v.to_string())),
        };
        return Err(config_error(format!(
            "{SHOWN} is not an lsfg-vk 2 configuration ({shown}), for example one left by an older plugin. \
             {RESET_HINT}"
        )));
    }
    data.entry("global")
        .or_insert_with(|| Value::Table(Table::new()));
    data.entry("profile")
        .or_insert_with(|| Value::Array(vec![]));
    let profiles_ok = match &data["profile"] {
        Value::Array(items) => items.iter().all(Value::is_table),
        _ => false,
    };
    if !data["global"].is_table() || !profiles_ok {
        return Err(config_error(format!(
            "{SHOWN} has an unexpected layout. {RESET_HINT}"
        )));
    }
    Ok(data)
}

fn unreadable(reason: &str) -> Error {
    config_error(format!("{SHOWN} cannot be read ({reason}). {RESET_HINT}"))
}

/// Replace a file [`load`] refuses with an empty lsfg-vk 2 one; the old file is copied next to it first.
/// Returns the copy's name, or `None` when the file is already usable (nothing is touched then).
pub fn reset(path: &Path) -> Result<Option<String>, Error> {
    match load(path) {
        Ok(_) => return Ok(None),
        Err(e) if e.name() == CONFIG_ERROR => {}
        Err(e) => return Err(e),
    }
    let mut backup = with_suffix(path, BACKUP_SUFFIX);
    let mut n = 1;
    while std::fs::symlink_metadata(&backup).is_ok() {
        // never replace an earlier copy: it may be the user's own file
        n += 1;
        backup = with_suffix(path, &format!("{BACKUP_SUFFIX}.{n}"));
    }
    let mut file = std::fs::File::open(path)?;
    write_atomic(
        &backup,
        Content::Reader(&mut file),
        &WriteOptions::default(),
    )?;
    save(path, &mut empty())?;
    Ok(Some(
        backup
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
    ))
}

fn profiles(data: &Table) -> &[Value] {
    match data.get("profile") {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

fn profiles_mut(data: &mut Table) -> &mut Vec<Value> {
    match data
        .entry("profile")
        .or_insert_with(|| Value::Array(vec![]))
    {
        Value::Array(items) => items,
        other => {
            *other = Value::Array(vec![]);
            match other {
                Value::Array(items) => items,
                _ => unreachable!(),
            }
        }
    }
}

/// The game ids a profile matches (`active_in`, one or a list).
pub fn profile_ids(profile: &Table) -> Vec<String> {
    match profile.get("active_in") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        _ => vec![],
    }
}

/// The profile's name, "" when it has none.
pub fn profile_name(profile: &Table) -> &str {
    profile
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// The index of the first profile that matches any of ids, as lsfg-vk itself picks the first match.
pub fn find(data: &Table, ids: &[String]) -> Option<usize> {
    profiles(data).iter().position(|p| {
        p.as_table()
            .is_some_and(|p| profile_ids(p).iter().any(|i| ids.contains(i)))
    })
}

/// The profile at `index`.
pub fn profile(data: &Table, index: usize) -> &Table {
    profiles(data)[index].as_table().expect("load checked it")
}

/// Every profile, in the file's order.
pub fn all(data: &Table) -> impl Iterator<Item = &Table> {
    profiles(data).iter().filter_map(Value::as_table)
}

pub fn is_placeholder(profile: &Table) -> bool {
    profile_ids(profile) == [PLACEHOLDER_ID]
}

/// Take ids out of every profile, so lsfg-vk stays out of that game; a profile left without ids goes.
pub fn remove_ids(data: &mut Table, ids: &[String]) {
    let mut kept = vec![];
    for mut value in std::mem::take(profiles_mut(data)) {
        let Some(profile) = value.as_table_mut() else {
            continue;
        };
        let known = profile_ids(profile);
        let rest: Vec<String> = known.iter().filter(|i| !ids.contains(i)).cloned().collect();
        if rest.len() == known.len() {
            kept.push(value);
        } else if !rest.is_empty() {
            profile.insert("active_in".into(), active_in(&rest));
            kept.push(value);
        }
    }
    *profiles_mut(data) = kept;
}

fn active_in(ids: &[String]) -> Value {
    match ids {
        [one] => Value::String(one.clone()),
        many => Value::Array(many.iter().cloned().map(Value::String).collect()),
    }
}

/// The profiles with their names in [`Parked`]: the ids, as conf.toml has no other name for a game, and a number for
/// each further profile with the same ones.
fn parked_keys(data: &mut Table) -> impl Iterator<Item = (String, &mut Table)> {
    let mut seen = BTreeMap::new();
    let profiles = profiles_mut(data).iter_mut();
    profiles
        .filter_map(Value::as_table_mut)
        .map(move |profile| {
            let key = match profile_ids(profile) {
                ids if ids.is_empty() => profile_name(profile).to_owned(),
                ids => ids.join("\n"),
            };
            let before = seen.entry(key.clone()).or_insert(0);
            *before += 1;
            match *before {
                1 => (key, profile),
                n => (format!("{key}\n\n{n}"), profile),
            }
        })
}

/// Give the profiles that name no model this one.
pub fn name_model(data: &mut Table, model: &str) {
    for profile in profiles_mut(data)
        .iter_mut()
        .filter_map(Value::as_table_mut)
    {
        if !profile.contains_key("model") && !is_placeholder(profile) {
            profile.insert("model".into(), model.into());
        }
    }
}

/// Put back what [`park`] took out.
pub fn unpark(data: &mut Table, parked: &Parked) {
    for (key, profile) in parked_keys(data) {
        profile.extend(parked.get(&key).cloned().unwrap_or_default());
    }
}

/// Forget what was taken out of profiles that are gone.
pub fn drop_gone(data: &mut Table, parked: &mut Parked) {
    let names: Vec<String> = parked_keys(data).map(|(name, _)| name).collect();
    parked.retain(|name, _| names.contains(name));
}

/// Make data a file that these versions of lsfg-vk take and that freezes no game; returns what that took out.
/// `lsfg4`: whether the DLL has LSFG 4.0, `None` when it is not there to look into. `default` stays then: nobody looks
/// again when the card with it is back, and lsfg-vk itself takes 3.1 when the DLL has no 4.0.
pub fn park(data: &mut Table, takes: Takes, lsfg4: Option<bool>) -> Parked {
    let mut parked = Parked::new();
    for (name, profile) in parked_keys(data) {
        let mut out = Table::new();
        let unsafe_model = match model(profile).as_deref() {
            Some("lsfg-4.0") => lsfg4 != Some(true),
            Some(LSFG_4) => lsfg4 == Some(false),
            _ => false,
        };
        if takes.old {
            for key in NEW_KEYS {
                out.extend(profile.remove(key).map(|value| (key.to_owned(), value)));
            }
        } else if unsafe_model {
            let wanted = profile.insert("model".into(), LSFG_3.into());
            out.extend(wanted.map(|value| ("model".to_owned(), value)));
        }
        // 2.0's "none" is gone in 2.1, which refuses the file for it
        for key in ["pacing", "pacing_mode"] {
            let none = |v: &Value| v.as_str().is_some_and(|v| v.eq_ignore_ascii_case("none"));
            if takes.new && profile.get(key).is_some_and(none) {
                out.extend(profile.remove(key).map(|value| (key.to_owned(), value)));
            }
        }
        if !out.is_empty() {
            parked.insert(name, out);
        }
    }
    parked
}

/// Create or change the profile matching ids; its other keys stay, also the model and HDR ([`set_image`]).
pub fn set_profile(data: &mut Table, name: &str, ids: &[String], settings: Settings) {
    profiles_mut(data).retain(|p| !p.as_table().is_some_and(is_placeholder));
    let index = match find(data, ids) {
        Some(index) => {
            let profile = profiles_mut(data)[index]
                .as_table_mut()
                .expect("load checked it");
            let known = profile_ids(profile);
            let missing: Vec<String> = ids.iter().filter(|i| !known.contains(i)).cloned().collect();
            if !missing.is_empty() {
                let all: Vec<Value> = known
                    .into_iter()
                    .chain(missing)
                    .map(Value::String)
                    .collect();
                profile.insert("active_in".into(), Value::Array(all));
            }
            index
        }
        None => {
            let mut profile = Table::new();
            profile.insert("name".into(), Value::String(name.to_owned()));
            profile.insert("active_in".into(), active_in(ids));
            profiles_mut(data).push(Value::Table(profile));
            profiles(data).len() - 1
        }
    };
    // lsfg-vk reloads a running game's settings from the first profile with the name it joined with
    let named = profile(data, index).get("name").cloned();
    let taken = named.is_some()
        && all(data)
            .take(index)
            .any(|p| p.get("name") == named.as_ref());
    let profile = profiles_mut(data)[index]
        .as_table_mut()
        .expect("load checked it");
    if let (true, Some(Value::String(name))) = (taken, named) {
        let name = format!("{name} ({})", ids[0]);
        profile.insert("name".into(), Value::String(name));
    }
    let mut keys = Table::try_from(settings).expect("numbers, switches and names");
    keys.remove("model");
    keys.remove("hdr");
    profile.extend(keys);
}

/// Set the model and HDR of the profile matching ids, for an lsfg-vk that takes them.
pub fn set_image(data: &mut Table, ids: &[String], settings: Settings) {
    let index = find(data, ids);
    let profile = index.and_then(|index| profiles_mut(data)[index].as_table_mut());
    let Some(profile) = profile else { return };
    let model = match settings.model {
        Model::Lsfg4 => LSFG_4,
        Model::Lsfg3 => LSFG_3,
    };
    profile.insert("model".into(), model.into());
    if settings.hdr != Hdr::of(profile) {
        settings.hdr.write(profile);
    }
}

/// Whether lsfg-vk may use FP16, which it may unless the file says no.
pub fn allows_fp16(data: &Table) -> bool {
    data["global"]
        .as_table()
        .and_then(|global| switch(global, "allow_fp16"))
        .unwrap_or(true)
}

/// Set a key of lsfg-vk's `[global]` section.
pub fn set_global(data: &mut Table, key: &str, value: Value) {
    if let Some(Value::Table(global)) = data.get_mut("global") {
        global.insert(key.into(), value);
    }
}

/// The DLL conf.toml names, which lsfg-vk uses before any other.
pub fn dll(data: &Table) -> Option<&str> {
    data["global"].get("dll").and_then(Value::as_str)
}

/// Name Lossless Scaling's DLL (`dll`, "" = not found) for an lsfg-vk that would not find it: one outside Steam's main
/// library (`main`), the only one lsfg-vk looks in, or one that moved to another library since. Any other path in the
/// file is the user's. Says whether it wrote one.
pub fn set_dll(data: &mut Table, dll: &str, main: &Path) -> bool {
    let wanted = match data["global"].get("dll") {
        Some(Value::String(path)) => {
            let path = Path::new(path);
            path.ends_with("Lossless Scaling/lsfg-vk.dll") && !path.exists()
        }
        Some(_) => false,
        None => !Path::new(dll).starts_with(main),
    };
    let write = wanted && !dll.is_empty();
    if write {
        set_global(data, "dll", Value::String(dll.to_owned()));
    }
    write
}

fn is_bare(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn key(key: &str) -> Result<String, Error> {
    match is_bare(key) {
        true => Ok(key.to_owned()),
        false => value(&Value::String(key.to_owned())),
    }
}

/// The value as TOML text; a table, a date and an infinite number have none here.
fn value(v: &Value) -> Result<String, Error> {
    Ok(match v {
        Value::Boolean(b) => b.to_string(),
        Value::Integer(i) => i.to_string(),
        Value::Float(f) if f.is_finite() => format!("{f:?}"),
        // JSON string escapes are valid TOML basic-string escapes; TOML also forbids a raw DEL, which JSON keeps.
        Value::String(s) => {
            dk::json::dumps(&serde_json::Value::String(s.clone()), None).replace('\x7f', "\\u007f")
        }
        Value::Array(items) => {
            let items: Result<Vec<String>, Error> = items.iter().map(value).collect();
            format!("[{}]", items?.join(", "))
        }
        other => {
            return Err(config_error(format!(
                "DeckyLS cannot write a value of type {} back; the file is left as it is.",
                other.type_str()
            )));
        }
    })
}

fn table<'a>(entries: impl Iterator<Item = (&'a String, &'a Value)>) -> Result<Vec<String>, Error> {
    entries
        .map(|(k, v)| Ok(format!("{} = {}", key(k)?, value(v)?)))
        .collect()
}

/// The file's text, as DeckyLS 1.x wrote it.
pub fn dumps(data: &Table) -> Result<String, Error> {
    let top = data
        .iter()
        .filter(|(k, _)| k.as_str() != "global" && k.as_str() != "profile");
    let mut lines = table(top)?;
    lines.push(String::new());
    lines.push("[global]".into());
    if let Some(Value::Table(global)) = data.get("global") {
        lines.extend(table(global.iter())?);
    }
    for profile in all(data) {
        lines.push(String::new());
        lines.push("[[profile]]".into());
        lines.extend(table(profile.iter())?);
    }
    let text = lines.join("\n") + "\n";
    // never write something that reads back differently
    if parse(&text).map_err(config_error)? != *data {
        return Err(config_error(
            "DeckyLS could not write the configuration without changing it; the file is left as it is.",
        ));
    }
    Ok(text)
}

/// Write data to path: a placeholder profile when it has none, the user's own file kept once as a backup.
pub fn save(path: &Path, data: &mut Table) -> Result<(), Error> {
    if profiles(data).is_empty() {
        // e.g. the last game turned off, or FP16 set first
        let mut placeholder = Table::new();
        placeholder.insert("name".into(), Value::String("DeckyLS: no game".into()));
        placeholder.insert("active_in".into(), Value::String(PLACEHOLDER_ID.into()));
        placeholder.insert("multiplier".into(), Value::Integer(1));
        *profiles_mut(data) = vec![Value::Table(placeholder)];
    }
    let text = dumps(data)?; // fails here, before any file is touched
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let backup = with_suffix(path, BACKUP_SUFFIX);
    if path.exists() && !backup.exists() {
        // atomic: an interrupted copy never stands in for the user's file
        let mut file = std::fs::File::open(path)?;
        write_atomic(
            &backup,
            Content::Reader(&mut file),
            &WriteOptions::default(),
        )?;
    }
    write_atomic(
        path,
        Content::Bytes(text.as_bytes()),
        &WriteOptions::default(),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::service::tests::TempDir;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    /// lsfg-vk reloads a running game's settings from the first profile with the name it joined with.
    #[test]
    fn a_profile_never_shares_the_name_of_an_earlier_one() {
        let name = |data: &Table, n: usize| profile(data, n)["name"].as_str().unwrap().to_owned();
        let mut data = empty();
        set_profile(&mut data, "Same", &ids(&["1"]), Settings::default());
        set_profile(&mut data, "Same", &ids(&["2"]), Settings::default());
        assert_eq!(
            (name(&data, 0), name(&data, 1)),
            ("Same".into(), "Same (2)".into())
        );
        // profiles of 1.x: the later one gets its own name with its next change, the first keeps its
        data = read(
            b"version = 2\n[[profile]]\nname='Same'\nactive_in='1'\n[[profile]]\nname='Same'\nactive_in='2'\n",
        )
        .unwrap();
        set_profile(&mut data, "x", &ids(&["1"]), Settings::default());
        set_profile(&mut data, "x", &ids(&["2"]), Settings::default());
        assert_eq!(
            (name(&data, 0), name(&data, 1)),
            ("Same".into(), "Same (2)".into())
        );
    }

    /// conf.toml as 1.0.0, 1.0.1 and 1.1.0 wrote it: a hand-made profile, a Steam game and a non-Steam one.
    const RELEASED: &str = include_str!("testdata/conf-1.1.0.toml");

    #[test]
    fn a_file_of_an_earlier_release_is_read_and_written_as_it_was() {
        let mut data = read(RELEASED.as_bytes()).unwrap();
        assert_eq!(dumps(&data).unwrap(), RELEASED);
        let settings: Vec<Settings> = all(&data).map(Settings::of).collect();
        let game = Settings {
            multiplier: 3,
            flow_scale: 0.75,
            performance_mode: true,
            ..Settings::default()
        };
        assert_eq!(
            settings,
            [
                Settings {
                    multiplier: 10,
                    ..Settings::default()
                },
                game,
                Settings {
                    multiplier: 1,
                    performance_mode: true,
                    ..Settings::default()
                },
            ]
        );
        assert!(!allows_fp16(&data));
        // the same settings saved again change nothing, other ones only their own lines
        set_profile(&mut data, "x", &ids(&["1145350"]), game);
        assert_eq!(dumps(&data).unwrap(), RELEASED);
        let faster = Settings {
            multiplier: 4,
            ..game
        };
        set_profile(&mut data, "x", &ids(&["1145350"]), faster);
        let changed = RELEASED.replace("multiplier = 3", "multiplier = 4");
        assert_eq!(dumps(&data).unwrap(), changed);
    }

    #[test]
    fn a_new_file_is_written_as_earlier_releases_wrote_it() {
        let mut data = load(Path::new("/nonexistent/conf.toml")).unwrap();
        set_global(&mut data, "allow_fp16", Value::Boolean(false));
        let name = "Hades \"II\"\u{7f}";
        set_profile(&mut data, name, &ids(&["1145350"]), Settings::default());
        assert_eq!(
            dumps(&data).unwrap(),
            "version = 2\n\n[global]\nallow_fp16 = false\n\n[[profile]]\nname = \"Hades \\\"II\\\"\\u007f\"\n\
             active_in = \"1145350\"\nmultiplier = 2\nflow_scale = 1.0\nperformance_mode = false\n\
             override_present_mode = true\npreserve_swapchain_image_count = false\n"
        );
    }

    /// A value of a wrong type takes nothing else with it, and keys DeckyLS does not know stay.
    #[test]
    fn a_damaged_key_leaves_the_others() {
        let mut data = read(
            b"version = 2\nnew = 'top'\n[global]\nallow_fp16 = 'yes'\nnew = [1]\n[[profile]]\nname = 7\n\
              active_in = ['1', 5]\nmultiplier = 'x'\nflow_scale = true\nperformance_mode = true\n\
              override_present_mode = 'no'\npreserve_swapchain_image_count = true\nnew = 1.5\n",
        )
        .unwrap();
        let settings = Settings {
            performance_mode: true,
            preserve_swapchain_image_count: true,
            ..Settings::default()
        };
        assert_eq!(Settings::of(profile(&data, 0)), settings);
        assert_eq!(profile_name(profile(&data, 0)), "");
        assert_eq!(profile_ids(profile(&data, 0)), ids(&["1"]));
        assert!(allows_fp16(&data));
        set_profile(&mut data, "x", &ids(&["1"]), settings);
        let text = dumps(&data).unwrap();
        assert!(text.contains("new = \"top\"\n"), "{text}");
        assert!(text.contains("allow_fp16 = \"yes\"\nnew = [1]\n"), "{text}");
        assert!(
            text.contains("multiplier = 2\nflow_scale = 1.0\n"),
            "{text}"
        );
        assert!(text.ends_with("new = 1.5\n"), "{text}");
    }

    /// As `lsfg-vk-cli validate` of 2.0.0 takes or refuses them (toml++'s `value<T>()`); nan and inf are no numbers in
    /// the panel's JSON.
    #[test]
    fn values_count_as_lsfg_vk_reads_them() {
        let of = |line: String| {
            let data = read(format!("version = 2\n[[profile]]\n{line}\n").as_bytes()).unwrap();
            Settings::of(profile(&data, 0))
        };
        for (text, multiplier) in [
            ("3", 3),
            ("3.0", 3),
            ("true", 1),
            ("3.5", 2),
            ("'3'", 2),
            ("nan", 2),
            ("inf", 2),
            ("9223372036854775808.0", 2), // i64::MAX + 1
            ("-1e300", 2),
        ] {
            let settings = of(format!("multiplier = {text}"));
            assert_eq!(settings.multiplier, multiplier, "{text}");
        }
        for (text, flow) in [
            ("0.5", 0.5),
            ("1", 1.0),
            ("nan", 1.0),
            ("-inf", 1.0),
            ("true", 1.0),
            ("'0.5'", 1.0),
        ] {
            assert_eq!(
                of(format!("flow_scale = {text}")).flow_scale,
                flow,
                "{text}"
            );
        }
        for (text, on) in [
            ("true", Some(true)),
            ("false", Some(false)),
            ("1", Some(true)),
            ("-2", Some(true)),
            ("0", Some(false)),
            ("0.0", None),
            ("''", None),
        ] {
            let settings = of(format!(
                "performance_mode = {text}\noverride_present_mode = {text}\npreserve_swapchain_image_count = {text}"
            ));
            let wanted = Settings {
                performance_mode: on.unwrap_or(false),
                override_present_mode: on.unwrap_or(true),
                preserve_swapchain_image_count: on.unwrap_or(false),
                ..Settings::default()
            };
            assert_eq!(settings, wanted, "{text}");
            let data = format!("version = 2\n[global]\nallow_fp16 = {text}\n");
            let data = read(data.as_bytes()).unwrap();
            assert_eq!(allows_fp16(&data), on.unwrap_or(true), "{text}");
        }
    }

    #[test]
    fn a_new_profile_keeps_every_id_and_a_very_small_number_is_written() {
        let mut data = read(b"version = 2\nsmall = 0.00001\n").unwrap();
        set_profile(&mut data, "Two", &ids(&["1", "a.exe"]), Settings::default());
        let text = dumps(&data).unwrap();
        assert!(text.starts_with("version = 2\nsmall = 1e-5\n"), "{text}");
        assert!(
            text.contains("name = \"Two\"\nactive_in = [\"1\", \"a.exe\"]\n"),
            "{text}"
        );
    }

    #[test]
    fn keys_and_values_it_cannot_write_leave_the_file_alone() {
        let data = read(b"version = 2\n\"a b\" = 1\n[global]\nwhen = 1979-05-27\n").unwrap();
        let e = dumps(&data).unwrap_err();
        assert_eq!(
            e.message(),
            "DeckyLS cannot write a value of type datetime back; the file is left as it is."
        );
        let data = read(b"version = 2\n\"a b\" = 1\n[global]\nx = {a = 1}\n").unwrap();
        assert!(dumps(&data).unwrap_err().message().contains("type table"));
        let data = read(b"version = 2\n\"a b\" = nan\n").unwrap();
        assert!(dumps(&data).unwrap_err().message().contains("type float"));
        let mut data = read(b"version = 2\n\"a b\" = 1\n").unwrap();
        set_profile(&mut data, "n", &ids(&["1"]), Settings::default());
        assert!(
            dumps(&data)
                .unwrap()
                .starts_with("version = 2\n\"a b\" = 1\n")
        );
    }

    #[test]
    fn refusals_name_the_file_without_its_path() {
        let dir = TempDir::new();
        let path = dir.join("conf.toml");
        std::fs::write(&path, "version = 1\n").unwrap();
        assert_eq!(
            load(&path).unwrap_err().message(),
            "~/.config/lsfg-vk/conf.toml is not an lsfg-vk 2 configuration (version = 1), for example one left by \
             an older plugin. Press Reset config file to start a new one; the old file is kept next to it."
        );
        std::fs::write(&path, "x = 'a'\n").unwrap();
        assert_eq!(
            load(&path).unwrap_err().message(),
            "~/.config/lsfg-vk/conf.toml is not an lsfg-vk 2 configuration (it gives no version), for example one \
             left by an older plugin. Press Reset config file to start a new one; the old file is kept next to it."
        );
        std::fs::write(&path, "version = '2'\n").unwrap();
        assert!(
            load(&path)
                .unwrap_err()
                .message()
                .contains("(version = \"2\")")
        );
        for (version, shown) in [
            ("nan", "nan"),
            ("1979-05-27", "1979-05-27"),
            ("{major = 1}", "{ major = 1 }"),
            ("[1979-05-27]", "[1979-05-27]"),
        ] {
            std::fs::write(&path, format!("version = {version}\n")).unwrap();
            let e = load(&path).unwrap_err().message().to_owned();
            assert!(e.contains(&format!("(version = {shown})")), "{e}");
        }
        std::fs::write(&path, "version = 2.0\n").unwrap();
        assert!(load(&path).is_ok());
        std::fs::write(&path, b"version = 2\n\xff").unwrap();
        assert_eq!(
            load(&path).unwrap_err().message(),
            "~/.config/lsfg-vk/conf.toml cannot be read (it is not plain UTF-8 text, see line 2). Press Reset \
             config file to start a new one; the old file is kept next to it."
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"version = 2\n\xff");
        std::fs::write(&path, "version = 2\nprofile = 3\n").unwrap();
        assert!(
            load(&path)
                .unwrap_err()
                .message()
                .contains("unexpected layout")
        );
        std::fs::write(&path, "version = 2\n[\n").unwrap();
        let e = load(&path).unwrap_err().message().to_owned();
        assert!(e.contains("(at line 2, column"), "{e}");
    }

    /// dotfiles: conf.toml and its backup may be links to files that do not exist yet; 1.x wrote through them.
    #[cfg(unix)]
    #[test]
    fn links_to_missing_files_are_written_through() {
        use std::os::unix::fs::symlink;
        let dir = TempDir::new();
        std::fs::create_dir(dir.join("lsfg-vk")).unwrap();
        let path = dir.join("lsfg-vk/conf.toml");
        symlink("../dotfiles/conf.toml", &path).unwrap();
        let mut data = load(&path).unwrap();
        set_global(&mut data, "allow_fp16", Value::Boolean(false));
        save(&path, &mut data).unwrap();
        assert!(path.is_symlink());
        let written = std::fs::read_to_string(dir.join("dotfiles/conf.toml")).unwrap();
        assert!(written.contains("allow_fp16 = false"));
        // a link for the backup: the user's file is copied through it before the next write
        symlink(
            "../dotfiles/conf.toml.bak",
            dir.join("lsfg-vk/conf.toml.bak-deckyls"),
        )
        .unwrap();
        save(&path, &mut data).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("dotfiles/conf.toml.bak")).unwrap(),
            written
        );
    }

    /// Only a missing file is an empty one: taking a file that cannot be read for empty would replace the user's.
    #[test]
    fn a_file_that_cannot_be_read_is_not_an_empty_one() {
        let dir = TempDir::new();
        let path = dir.0.join("conf.toml");
        assert!(load(&path).is_ok());
        std::fs::create_dir(&path).unwrap(); // reading a folder fails for root too
        assert_eq!(load(&path).unwrap_err().name(), CONFIG_ERROR);
        assert!(reset(&path).is_err());
        assert!(path.is_dir());
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, "version = 2\n[global]\nx = =\n").unwrap();
        let why = load(&path).unwrap_err().message().to_owned();
        assert!(why.contains("(at line 3, column 5)"), "{why}");
    }

    #[test]
    fn reset_keeps_every_earlier_copy() {
        let dir = TempDir::new();
        let path = dir.join("conf.toml");
        assert_eq!(reset(&path).unwrap(), None);
        std::fs::write(&path, "version = 1\n").unwrap();
        std::fs::write(dir.join("conf.toml.bak-deckyls"), "mine").unwrap();
        assert_eq!(
            reset(&path).unwrap().as_deref(),
            Some("conf.toml.bak-deckyls.2")
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("conf.toml.bak-deckyls")).unwrap(),
            "mine"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("conf.toml.bak-deckyls.2")).unwrap(),
            "version = 1\n"
        );
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("deckyls-no-game")
        );
        assert_eq!(reset(&path).unwrap(), None);
    }

    /// A game is known by its ids and only a profile without any by its name, so edits by hand lose or mix up nothing.
    #[test]
    fn what_was_parked_goes_back_to_its_profile_after_the_file_was_edited() {
        let mut data = read(
            b"version = 2\n[[profile]]\nname='A'\nmodel='a'\n[[profile]]\nname='B'\nmodel='b'\n\
              [[profile]]\nname='G'\nactive_in='10'\nmodel='g'\n[[profile]]\nname='H'\nactive_in='10'\nmodel='h'\n",
        )
        .unwrap();
        let parked = park(&mut data, Takes::BOTH, None);
        // the names in parked.json, which the next start reads
        assert!(parked.keys().eq(["10", "10\n\n2", "A", "B"]));
        // "A" is gone and "G" has another name
        data = read(
            b"version = 2\n[[profile]]\nname='B'\n[[profile]]\nname='New'\nactive_in='10'\n\
              [[profile]]\nname='H'\nactive_in='10'\n",
        )
        .unwrap();
        unpark(&mut data, &parked);
        let models: Vec<_> = all(&data).map(model).collect();
        assert_eq!(models, ["b", "g", "h"].map(|m| Some(m.to_owned())));
    }

    #[test]
    fn profiles_are_found_changed_and_removed_like_lsfg_vk_reads_them() {
        let mut data = read(
            b"version = 2\n[[profile]]\nname='a'\nactive_in=['1', 2, 'x.exe']\n[[profile]]\nname='b'\nactive_in='1'\n\
             [[profile]]\nname='none'\n",
        )
        .unwrap();
        assert_eq!(find(&data, &ids(&["1"])), Some(0));
        assert_eq!(profile_ids(profile(&data, 0)), ids(&["1", "x.exe"]));
        set_profile(&mut data, "n", &ids(&["x.exe", "9"]), Settings::default());
        assert_eq!(
            profile(&data, 0)["active_in"],
            Value::Array(vec!["1".into(), "x.exe".into(), "9".into()])
        );
        remove_ids(&mut data, &ids(&["1", "x.exe"]));
        assert_eq!(profile(&data, 0)["active_in"], Value::String("9".into()));
        assert_eq!(all(&data).count(), 2); // "b" went; the profile without ids stays
        remove_ids(&mut data, &ids(&["9"]));
        let dir = TempDir::new();
        let path = dir.join("lsfg-vk").join("conf.toml");
        save(&path, &mut data).unwrap();
        assert!(!dir.join("lsfg-vk/conf.toml.bak-deckyls").exists());
        save(&path, &mut data).unwrap();
        assert!(dir.join("lsfg-vk/conf.toml.bak-deckyls").exists());
        let back = load(&path).unwrap();
        assert!(all(&back).any(is_placeholder) || all(&back).count() == 1);
    }

    /// Every value DeckyLS writes back.
    fn writable() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            any::<bool>().prop_map(Value::Boolean),
            any::<i64>().prop_map(Value::Integer),
            any::<f64>()
                .prop_filter("finite", |f| f.is_finite())
                .prop_map(Value::Float),
            any::<String>().prop_map(Value::String),
            "[\\x00-\\x1f\\x7f\"'\\\\#😀]{0,6}".prop_map(Value::String),
        ];
        leaf.prop_recursive(3, 12, 4, |inner| {
            prop::collection::vec(inner, 0..4).prop_map(Value::Array)
        })
    }

    fn section() -> impl Strategy<Value = Table> {
        let key = prop_oneof![
            "[a-z_]{1,8}",
            "\\PC{0,6}",
            "[\\x00-\\x1f\\x7f\".\\]= ]{0,4}"
        ];
        prop::collection::vec((key, writable()), 0..4).prop_map(|all| all.into_iter().collect())
    }

    /// A usable conf.toml: keys and values of any kind DeckyLS writes back, one profile per game.
    fn usable() -> impl Strategy<Value = Table> {
        let profiles = prop::collection::vec((section(), any::<String>()), 1..4);
        (section(), section(), profiles).prop_map(|(mut data, global, profiles)| {
            let profiles = profiles.into_iter().enumerate().map(|(n, (mut p, name))| {
                p.insert("name".into(), Value::String(name));
                p.insert("active_in".into(), Value::String(n.to_string()));
                Value::Table(p)
            });
            data.insert("version".into(), Value::Integer(VERSION));
            data.insert("global".into(), Value::Table(global));
            data.insert("profile".into(), Value::Array(profiles.collect()));
            data
        })
    }

    /// Any content is read or refused with the error the panel offers Reset config file for.
    fn read_or_refused(bytes: &[u8]) -> Result<(), TestCaseError> {
        if let Err(e) = read(bytes) {
            prop_assert_eq!(e.name(), CONFIG_ERROR);
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn what_is_written_reads_back_the_same(data in usable()) {
            let text = dumps(&data).unwrap();
            let back = read(text.as_bytes()).unwrap();
            prop_assert_eq!(&back, &data);
            prop_assert_eq!(dumps(&back).unwrap(), text); // the order too
        }

        #[test]
        fn a_changed_game_leaves_the_rest_of_the_file_as_it_was(data in usable(), name in any::<String>()) {
            let mut changed = read(dumps(&data).unwrap().as_bytes()).unwrap();
            set_profile(&mut changed, &name, &ids(&["new"]), Settings::default());
            let mut back = read(dumps(&changed).unwrap().as_bytes()).unwrap();
            let added = profiles_mut(&mut back).pop().unwrap();
            prop_assert_eq!(&added["multiplier"], &Value::Integer(2));
            prop_assert_eq!(back, data);
        }

        #[test]
        fn any_bytes_are_read_or_refused(bytes in prop::collection::vec(any::<u8>(), 0..128)) {
            read_or_refused(&bytes)?;
        }

        #[test]
        fn toml_like_text_is_read_or_refused(
            text in "(version = 2\n)?(\\[\\[profile\\]\\]\n|\\[global\\]\n|[a-z\"é.]{1,3} ?= ?|[\\[\\]{},'\"\\\\#é😀\r\n0-9.eT:+-]{1,4}){0,12}",
        ) {
            read_or_refused(text.as_bytes())?;
        }

        #[test]
        fn a_cut_file_is_read_or_refused(data in usable(), cut in any::<prop::sample::Index>()) {
            let text = dumps(&data).unwrap();
            read_or_refused(&text.as_bytes()[..cut.index(text.len())])?;
        }
    }

    #[test]
    fn values_nested_too_deep_are_refused() {
        let deep = 100_000;
        for text in [
            format!("version = 2\nx = {}", "[".repeat(deep)),
            format!("version = 2\nx = {}{}", "[".repeat(deep), "]".repeat(deep)),
            format!("version = 2\nx = {}", "{a = ".repeat(deep)),
            format!("version = 2\n{}a = 1\n", "a.".repeat(deep)),
            format!("version = 2\n[{}a]\n", "a.".repeat(deep)),
        ] {
            assert_eq!(read(text.as_bytes()).unwrap_err().name(), CONFIG_ERROR);
        }
    }
}
