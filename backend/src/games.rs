// SPDX-License-Identifier: BSD-3-Clause
// Copyright (c) 2026 Rayek

//! Installed games, read from Steam's files without starting anything: app manifests in every library, and
//! the non-Steam shortcuts with the executable they start (lsfg-vk can match those by it).

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

use regex::Regex;

use crate::py;
use crate::status::steam_libraries;

/// Steam tools (Proton, runtimes...) are left out by the panel, which knows app types.
const LOSSLESS_SCALING: u64 = 993090;
/// The characters of an app manifest DeckyLS reads (`f.read(65536)` in text mode).
const READ_CHARS: usize = 65536;
static FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)^\s*"(appid|name)"\s+"((?:[^"\\]|\\.)*)"\s*$"#).expect("a valid pattern")
});

/// One installed game.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub appid: u64,
    pub name: String,
    /// The Windows .exe a shortcut starts, else "".
    pub exe: String,
}

/// `\x` → `x` (`re.sub(r"\\(.)", r"\1", text)`).
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && next != '\n'
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

/// The entries of `folder` matching `prefix*suffix` (a glob without dot files), in the folder's own order.
fn glob(folder: &Path, prefix: &str, suffix: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return vec![];
    };
    entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            !name.starts_with('.')
                && name.len() >= prefix.len() + suffix.len()
                && name.starts_with(prefix)
                && name.ends_with(suffix)
        })
        .map(|e| e.path())
        .collect()
}

/// Insert or replace by appid, keeping the first position (a Python dict).
fn put(games: &mut Vec<Game>, game: Game) {
    match games.iter_mut().find(|g| g.appid == game.appid) {
        Some(known) => *known = game,
        None => games.push(game),
    }
}

pub fn steam_games(home: &Path) -> Vec<Game> {
    let mut games = vec![];
    for library in steam_libraries(home) {
        for path in glob(&library.join("steamapps"), "appmanifest_", ".acf") {
            let Ok(data) = read_head(&path) else {
                continue; // removed or unreadable while listed: that game is left out of the list
            };
            let text: String = py::text_mode(&data).chars().take(READ_CHARS).collect();
            let (mut appid, mut name) = (None, None);
            for found in FIELD.captures_iter(&text) {
                // the app's own keys come before nested sections
                let value = unescape(&found[2]);
                match &found[1] {
                    "appid" => appid = appid.or(Some(value)),
                    _ => name = name.or(Some(value)),
                }
            }
            let (appid, name) = (appid.unwrap_or_default(), name.unwrap_or_default());
            // shortcut: ASCII digits only, where Python's isdecimal() also took other scripts' digits
            if appid.is_empty() || !appid.bytes().all(|b| b.is_ascii_digit()) || name.is_empty() {
                continue;
            }
            let Ok(appid) = appid.parse::<u64>() else {
                continue;
            };
            if appid != LOSSLESS_SCALING {
                put(
                    &mut games,
                    Game {
                        appid,
                        name,
                        exe: String::new(),
                    },
                );
            }
        }
    }
    games
}

/// Enough bytes for [`READ_CHARS`] characters, however they are encoded.
fn read_head(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut data = vec![];
    std::fs::File::open(path)?
        .take(READ_CHARS as u64 * 4 + 4)
        .read_to_end(&mut data)?;
    Ok(data)
}

/// A value of Steam's binary KeyValues.
#[derive(Clone, Debug, PartialEq)]
enum Kv {
    Map(Vec<(String, Kv)>),
    Text(String),
    Int(u64),
    Float(f32),
}

fn set(out: &mut Vec<(String, Kv)>, key: String, value: Kv) {
    match out.iter_mut().find(|(k, _)| *k == key) {
        Some((_, known)) => *known = value,
        None => out.push((key, value)),
    }
}

/// Steam's binary KeyValues from `i`: (map, next offset); `None` on anything it does not know or nested deeper
/// than any Steam file (1.1.0 raised RecursionError there and the whole panel failed; here the file counts as damaged).
fn binary_vdf(data: &[u8], mut i: usize, depth: usize) -> Option<(Vec<(String, Kv)>, usize)> {
    if depth > 64 {
        return None;
    }
    let mut out = vec![];
    let text = |data: &[u8], i: usize| -> Option<(String, usize)> {
        let end = i + data.get(i..)?.iter().position(|b| *b == 0)?;
        Some((String::from_utf8_lossy(&data[i..end]).into_owned(), end + 1))
    };
    let bytes = |data: &[u8], i: usize, n: usize| data.get(i..i + n).map(<[u8]>::to_vec);
    while i < data.len() {
        let kind = data[i];
        i += 1;
        if kind == 0x08 {
            return Some((out, i));
        }
        let (key, next) = text(data, i)?;
        i = next;
        let value = match kind {
            0x00 => {
                let (map, next) = binary_vdf(data, i, depth + 1)?;
                i = next;
                Kv::Map(map)
            }
            0x01 => {
                let (value, next) = text(data, i)?;
                i = next;
                Kv::Text(value)
            }
            0x02 => {
                let b = bytes(data, i, 4)?;
                i += 4;
                Kv::Int(u32::from_le_bytes(b.try_into().ok()?).into())
            }
            0x03 => {
                let b = bytes(data, i, 4)?;
                i += 4;
                Kv::Float(f32::from_le_bytes(b.try_into().ok()?))
            }
            0x07 => {
                let b = bytes(data, i, 8)?;
                i += 8;
                Kv::Int(u64::from_le_bytes(b.try_into().ok()?))
            }
            _ => return None,
        };
        set(&mut out, key, value);
    }
    Some((out, i))
}

fn shortcut_files(home: &Path) -> Vec<PathBuf> {
    let userdata = home.join(".local/share/Steam/userdata");
    glob(&userdata, "", "")
        .into_iter()
        .map(|user| user.join("config").join("shortcuts.vdf"))
        .filter(|path| path.parent().is_some_and(Path::is_dir) && path.symlink_metadata().is_ok())
        .collect()
}

/// Non-Steam shortcuts of every Steam user on the device.
pub fn shortcut_games(home: &Path) -> Vec<Game> {
    let mut games = vec![];
    for path in shortcut_files(home) {
        let Some((root, _)) = std::fs::read(&path).ok().and_then(|d| binary_vdf(&d, 0, 0)) else {
            continue; // unreadable or damaged: that user's shortcuts are left out, the other games still show
        };
        let shortcuts = root
            .into_iter()
            .find(|(k, _)| k.to_lowercase() == "shortcuts")
            .map(|(_, v)| v);
        let Some(Kv::Map(shortcuts)) = shortcuts else {
            continue;
        };
        for (_, entry) in shortcuts {
            let Kv::Map(entry) = entry else {
                continue;
            };
            let mut fields: Vec<(String, Kv)> = vec![];
            for (k, v) in entry {
                set(&mut fields, k.to_lowercase(), v);
            }
            let get = |key: &str| fields.iter().find(|(k, _)| k == key).map(|(_, v)| v);
            let (Some(Kv::Int(appid)), Some(Kv::Text(name))) = (get("appid"), get("appname"))
            else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            // a value other than text never ends in .exe
            let exe = match get("exe") {
                Some(Kv::Text(exe)) => {
                    let exe = py::strip(exe).trim_matches('"').replace('\\', "/");
                    exe.rsplit('/').next().unwrap_or("").to_owned()
                }
                _ => String::new(),
            };
            // Only a Windows .exe is a name lsfg-vk will see; a launcher such as flatpak or a script is not.
            let exe = if exe.to_lowercase().ends_with(".exe") {
                exe
            } else {
                String::new()
            };
            put(
                &mut games,
                Game {
                    appid: *appid,
                    name: name.clone(),
                    exe,
                },
            );
        }
    }
    games
}

type Stamp = Vec<(PathBuf, Option<SystemTime>)>;

/// What changes when a game is installed, removed or added as a shortcut: the mtime of every library's
/// steamapps folder (app manifests are added and deleted there) and of every shortcuts.vdf.
fn stamp(home: &Path) -> Stamp {
    let mut shortcuts = shortcut_files(home);
    shortcuts.sort_by(|a, b| {
        a.as_os_str()
            .as_encoded_bytes()
            .cmp(b.as_os_str().as_encoded_bytes())
    });
    steam_libraries(home)
        .into_iter()
        .map(|library| library.join("steamapps"))
        .chain(shortcuts)
        .map(|path| {
            let when = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            (path, when)
        })
        .collect()
}

/// The games of one home, read again only when the stamp changes, as the panel asks every 5 s.
#[derive(Default)]
pub struct Installed(Arc<Mutex<Cache>>);

/// The home the games were read for, its stamp then, and the games.
type Cache = Option<(PathBuf, Stamp, Vec<Game>)>;

impl Installed {
    /// Every installed game, read off the event loop as 1.1.0 did (`asyncio.to_thread`): a sleeping SD card would
    /// hold every other call.
    pub async fn get(&self, home: &Path) -> Vec<Game> {
        let (cache, home) = (Arc::clone(&self.0), home.to_owned());
        match tokio::task::spawn_blocking(move || read(&cache, &home)).await {
            Ok(games) => games,
            Err(e) => std::panic::resume_unwind(e.into_panic()), // the call fails as 1.1.0's exception did
        }
    }
}

fn read(cache: &Mutex<Cache>, home: &Path) -> Vec<Game> {
    let now = stamp(home);
    let mut cache = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((known, when, games)) = &*cache
        && known == home
        && *when == now
    {
        return games.clone();
    }
    let mut games = steam_games(home);
    games.extend(shortcut_games(home));
    *cache = Some((home.to_owned(), now, games.clone()));
    games
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::TempDir;

    fn kv(kind: u8, key: &str, value: &[u8]) -> Vec<u8> {
        let mut out = vec![kind];
        out.extend(key.as_bytes());
        out.push(0);
        out.extend(value);
        out
    }

    fn text(key: &str, value: &str) -> Vec<u8> {
        let mut v = value.as_bytes().to_vec();
        v.push(0);
        kv(1, key, &v)
    }

    #[test]
    fn steam_games_come_from_app_manifests() {
        let home = TempDir::new();
        let apps = home.0.join(".local/share/Steam/steamapps");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::write(
            apps.join("appmanifest_1145350.acf"),
            "\"AppState\"\r\n{\r\n\t\"appid\"\t\t\"1145350\"\r\n\t\"name\"\t\t\"Hades \\\"II\\\"\"\r\n\t\"x\"\r\n\t{\r\n\
             \t\t\"name\"\t\t\"nested\"\r\n\t}\r\n}\r\n",
        )
        .unwrap();
        std::fs::write(
            apps.join("appmanifest_993090.acf"),
            "\"appid\" \"993090\"\n\"name\" \"LS\"\n",
        )
        .unwrap();
        std::fs::write(
            apps.join("appmanifest_1.acf"),
            "\"appid\" \"x1\"\n\"name\" \"Bad\"\n",
        )
        .unwrap();
        std::fs::write(apps.join("appmanifest_2.acf"), "\"appid\" \"2\"\n").unwrap();
        assert_eq!(
            steam_games(&home.0),
            vec![Game {
                appid: 1145350,
                name: "Hades \"II\"".into(),
                exe: String::new()
            }]
        );
    }

    #[test]
    fn a_zero_filled_shortcuts_file_is_damaged_not_fatal() {
        let home = TempDir::new();
        let config = home.0.join(".local/share/Steam/userdata/42/config");
        std::fs::create_dir_all(&config).unwrap();
        // two zero bytes are one more nested map: a power cut's zero-filled file nests far past any real one
        std::fs::write(config.join("shortcuts.vdf"), vec![0u8; 1 << 20]).unwrap();
        let games = std::thread::Builder::new()
            .stack_size(1 << 20) // under the blocking pool's 2 MiB: the depth cap holds, not a big stack
            .spawn(move || shortcut_games(&home.0))
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(games, vec![]);
    }

    #[test]
    fn shortcuts_come_from_the_binary_vdf() {
        let home = TempDir::new();
        let config = home.0.join(".local/share/Steam/userdata/42/config");
        std::fs::create_dir_all(&config).unwrap();
        let mut entry = vec![];
        entry.extend(kv(2, "appid", &0x8000_0001u32.to_le_bytes()));
        entry.extend(text("AppName", "My Game"));
        entry.extend(text("Exe", " \"C:\\Games\\My Game.EXE\" "));
        entry.push(8);
        let mut other = vec![];
        other.extend(kv(2, "AppID", &0x8000_0002u32.to_le_bytes()));
        other.extend(text("appname", "Flatpak"));
        other.extend(text("exe", "/usr/bin/flatpak"));
        other.extend(kv(3, "f", &1.5f32.to_le_bytes()));
        other.push(8);
        let mut data = kv(0, "Shortcuts", &[]);
        data.extend(kv(0, "0", &entry));
        data.extend(kv(0, "1", &other));
        data.extend([8, 8]);
        std::fs::write(config.join("shortcuts.vdf"), &data).unwrap();
        let games = shortcut_games(&home.0);
        assert_eq!(
            games,
            vec![
                Game {
                    appid: 0x8000_0001,
                    name: "My Game".into(),
                    exe: "My Game.EXE".into()
                },
                Game {
                    appid: 0x8000_0002,
                    name: "Flatpak".into(),
                    exe: String::new()
                },
            ]
        );
        std::fs::write(config.join("shortcuts.vdf"), [0x00, b'a', 0, 0x09, b'k', 0]).unwrap();
        assert!(shortcut_games(&home.0).is_empty());
        let installed = Installed::default();
        assert!(read(&installed.0, &home.0).is_empty());
    }
}
