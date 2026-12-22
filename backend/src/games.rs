// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! Installed games, read from Steam's files without starting anything: app manifests in every library, and
//! the non-Steam shortcuts with the executable they start (lsfg-vk can match those by it).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use dk::{Error, steam};

/// Steam tools (Proton, runtimes...) are left out by the panel, which knows app types.
const LOSSLESS_SCALING: u64 = 993090;

/// One installed game.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub appid: u64,
    pub name: String,
    /// The Windows .exe a shortcut starts, else "".
    pub exe: String,
}

/// The file name of the Windows .exe a shortcut starts; a launcher such as flatpak or a script is not a name lsfg-vk
/// will see.
fn exe_name(exe: &str) -> String {
    let name = exe.rsplit(['/', '\\']).next().unwrap_or("");
    match name.to_lowercase().ends_with(".exe") {
        true => name.to_owned(),
        false => String::new(),
    }
}

/// Every installed Steam game, then the non-Steam shortcuts of every Steam user on the device.
fn all(home: &Path) -> Vec<Game> {
    let root = steam::root(home);
    let apps = steam::apps(&root).into_iter().map(|app| Game {
        appid: app.appid,
        name: app.name,
        exe: String::new(),
    });
    let mut games: Vec<Game> = apps.filter(|g| g.appid != LOSSLESS_SCALING).collect();
    for shortcut in steam::shortcuts(&root) {
        let appid = shortcut.appid.into();
        if shortcut.name.is_empty() || games.iter().any(|g| g.appid == appid) {
            continue;
        }
        games.push(Game {
            appid,
            name: shortcut.name,
            exe: exe_name(&shortcut.exe),
        });
    }
    games
}

type Stamp = Vec<(PathBuf, Option<SystemTime>)>;

/// What changes when a game is installed, removed or added as a shortcut: the mtime of every library's
/// steamapps folder (app manifests are added and deleted there) and of every shortcuts.vdf.
fn stamp(home: &Path) -> Stamp {
    let root = steam::root(home);
    let mut shortcuts: Vec<PathBuf> = std::fs::read_dir(root.join("userdata"))
        .map(|users| {
            users
                .flatten()
                .map(|user| user.path().join("config").join("shortcuts.vdf"))
                .collect()
        })
        .unwrap_or_default();
    shortcuts.sort();
    steam::libraries(&root)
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
    /// Every installed game, read off the event loop: a sleeping SD card would hold every other call.
    pub async fn get(&self, home: &Path) -> Result<Vec<Game>, Error> {
        let (cache, home) = (Arc::clone(&self.0), home.to_owned());
        dk::blocking(move || Ok(read(&cache, &home))).await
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
    let games = all(home);
    *cache = Some((home.to_owned(), now, games.clone()));
    games
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::tests::TempDir;
    use dk::steam::fake::FakeSteam;

    fn game(appid: u64, name: &str, exe: &str) -> Game {
        Game {
            appid,
            name: name.into(),
            exe: exe.into(),
        }
    }

    /// A home folder whose Steam is `steam`'s content, moved there.
    fn home_of(steam: &FakeSteam) -> TempDir {
        let home = TempDir::new();
        let root = steam::root(&home.0);
        std::fs::create_dir_all(root.parent().unwrap()).unwrap();
        std::fs::rename(&steam.root, &root).unwrap();
        home
    }

    #[test]
    fn games_and_shortcuts_are_listed_without_lossless_scaling() {
        let fake = FakeSteam::new();
        fake.app(&fake.root, 1145350, "Hades \"II\"", "Hades II");
        fake.app(&fake.root, 993090, "Lossless Scaling", "Lossless Scaling");
        fake.shortcut("42", 0x8000_0001, "My Game", "C:\\Games\\My Game.EXE");
        fake.shortcut("42", 0x8000_0002, "Flatpak", "/usr/bin/flatpak");
        fake.shortcut("42", 0x8000_0003, "", "x.exe");
        let home = home_of(&fake);
        assert_eq!(
            all(&home.0),
            vec![
                game(1145350, "Hades \"II\"", ""),
                game(0x8000_0001, "My Game", "My Game.EXE"),
                game(0x8000_0002, "Flatpak", ""),
            ]
        );
    }

    #[test]
    fn a_damaged_shortcuts_file_leaves_the_other_games_and_is_read_again_when_fixed() {
        let fake = FakeSteam::new();
        fake.app(&fake.root, 10, "Ten", "Ten");
        fake.shortcut("42", 0x8000_0001, "Mine", "/g/mine.exe");
        let home = home_of(&fake);
        let file = steam::root(&home.0).join("userdata/42/config/shortcuts.vdf");
        let good = std::fs::read(&file).unwrap();
        // what a power cut leaves: two zero bytes are one more nested map
        std::fs::write(&file, vec![0u8; 1 << 20]).unwrap();
        let installed = Installed::default();
        assert_eq!(read(&installed.0, &home.0), vec![game(10, "Ten", "")]);
        std::fs::write(&file, good).unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        let opened = std::fs::File::options().write(true).open(&file).unwrap();
        opened.set_modified(later).unwrap();
        assert_eq!(
            read(&installed.0, &home.0),
            vec![game(10, "Ten", ""), game(0x8000_0001, "Mine", "mine.exe")]
        );
    }
}
