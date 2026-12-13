// SPDX-License-Identifier: BSD-3-Clause
// Copyright (c) 2026 Rayek

//! What is true on the device right now: Lossless Scaling's DLL, the running game, whether lsfg-vk attached to it,
//! and other plugins that also manage lsfg-vk.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use regex::Regex;
use serde_json::{Value, json};

use crate::py;

const LS_DIR: &str = "Lossless Scaling";
/// Only the "lsfg-vk" beta branch of Lossless Scaling has it.
const LS_DLL: &str = "lsfg-vk.dll";
/// /proc/<pid>/stat counts in USER_HZ, which Linux fixes at 100 for user space.
const CLK_TCK: f64 = 100.0;

static LIBRARY_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^\s*"path"\s+"(.*)"\s*$"#).expect("a valid pattern"));
static USING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\(lsfg-vk\) \[INFO\]: Using profile with name '(.*)' \(identified via (.*)\)")
        .expect("a valid pattern")
});
/// Sibling plugins that install or configure lsfg-vk too; two managers of one config file confuse users.
static RIVALS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)lsfg|mako").expect("a valid pattern"));

/// Steam's root and every library folder libraryfolders.vdf names, without repeats.
pub fn steam_libraries(home: &Path) -> Vec<PathBuf> {
    let root = home.join(".local").join("share").join("Steam");
    let mut paths = vec![root.clone()];
    if let Ok(data) = std::fs::read(root.join("steamapps").join("libraryfolders.vdf")) {
        let text = py::text_mode(&data);
        for found in LIBRARY_PATH.captures_iter(&text) {
            paths.push(PathBuf::from(found[1].replace("\\\\", "\\")));
        }
    }
    let mut unique: Vec<PathBuf> = vec![];
    for path in paths {
        // as text, as Python compared them: "/a/" and "/a" are two
        if !unique.iter().any(|u| u.as_os_str() == path.as_os_str()) {
            unique.push(path);
        }
    }
    unique
}

/// `{"installed": bool, "dll": path or ""}`: installed without the DLL means the wrong Steam branch.
pub fn lossless_scaling(home: &Path) -> Value {
    let mut installed = false;
    for library in steam_libraries(home) {
        let folder = library.join("steamapps").join("common").join(LS_DIR);
        if folder.is_dir() {
            installed = true;
            let dll = folder.join(LS_DLL);
            if dll.is_file() {
                return json!({"installed": true, "dll": dll.to_string_lossy()});
            }
        }
    }
    json!({"installed": installed, "dll": ""})
}

/// Steam's reaper for a game.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    /// The file name of what it launched.
    pub exe: String,
    /// Its start, in seconds since the epoch.
    pub started: f64,
}

/// Steam's reaper for the game whose `AppId=` argument is `key` (`str(appid)`), or `None`.
pub fn find_game(key: &str, proc: &Path) -> Option<Running> {
    let key = format!("AppId={key}");
    let mut pids: Vec<PathBuf> = std::fs::read_dir(proc)
        .ok()?
        .flatten()
        .filter(|e| {
            e.file_name()
                .as_encoded_bytes()
                .first()
                .is_some_and(u8::is_ascii_digit)
        })
        .map(|e| e.path())
        .collect();
    // glob.glob lists the folder in its own order; /proc's is by pid
    pids.sort_by_key(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.parse::<u64>().ok())
    });
    for pid in pids {
        let Ok(cmdline) = std::fs::read(pid.join("cmdline")) else {
            continue; // the process ended while being read
        };
        let argv: Vec<&[u8]> = cmdline.split(|b| *b == 0).collect();
        if !argv[0].ends_with(b"/reaper") || !argv.contains(&key.as_bytes()) {
            continue;
        }
        return Some(Running {
            exe: launched_exe(&argv),
            started: started(&pid, proc),
        });
    }
    None
}

/// The game's file name: the last Windows .exe (Proton), else the program after the last "--" (native).
fn launched_exe(argv: &[&[u8]]) -> String {
    let args: Vec<String> = argv
        .iter()
        .filter(|a| !a.is_empty())
        .map(|a| String::from_utf8_lossy(a).into_owned())
        .collect();
    let mut exe = args
        .iter()
        .rev()
        .find(|a| a.to_lowercase().ends_with(".exe"))
        .cloned()
        .unwrap_or_default();
    if exe.is_empty()
        && let Some(last) = args.iter().rposition(|a| a == "--")
    {
        exe = args.get(last + 1).cloned().unwrap_or_default();
    }
    let exe = exe.replace('\\', "/");
    exe.rsplit('/').next().unwrap_or("").to_owned()
}

/// Process start time in epoch seconds (from /proc/<pid>/stat and the boot time), 0 when unknown.
fn started(pid: &Path, proc: &Path) -> f64 {
    let ticks = std::fs::read(pid.join("stat")).ok().and_then(|stat| {
        let at = stat.iter().rposition(|b| *b == b')')?;
        let field = stat[at + 1..]
            .split(|b| b.is_ascii_whitespace())
            .filter(|f| !f.is_empty())
            .nth(19)?;
        std::str::from_utf8(field).ok()?.parse::<i64>().ok()
    });
    let boot = std::fs::read(proc.join("stat")).ok().and_then(|stat| {
        let line = stat
            .split(|b| *b == b'\n')
            .find(|l| l.starts_with(b"btime "))?;
        let field = line.split(|b| b.is_ascii_whitespace()).nth(1)?;
        std::str::from_utf8(field).ok()?.parse::<i64>().ok()
    });
    match (ticks, boot) {
        (Some(ticks), Some(boot)) => boot as f64 + ticks as f64 / CLK_TCK,
        _ => 0.0,
    }
}

/// lsfg-vk's log lines since an epoch time; it logs through the Steam client into the user journal.
pub async fn journal_since(since: f64) -> Vec<String> {
    let argv = [
        "journalctl".to_owned(),
        "--user".into(),
        "--no-pager".into(),
        "-o".into(),
        "cat".into(),
        format!("--since=@{}", since.trunc() as i64),
        "SYSLOG_IDENTIFIER=steam".into(),
    ];
    match dk::process::run(&argv, Duration::from_secs(10), Default::default()).await {
        Ok(output) => py::splitlines(&output.stdout_text())
            .into_iter()
            .filter(|l| l.contains("(lsfg-vk)"))
            .map(str::to_owned)
            .collect(),
        Err(_) => vec![],
    }
}

/// (profile name, how it was identified) from the latest "Using profile" line.
pub fn attached_profile(lines: &[String]) -> Option<(String, String)> {
    lines.iter().rev().find_map(|line| {
        let found = USING.captures(line)?;
        Some((found[1].to_owned(), found[2].to_owned()))
    })
}

/// The names found in a plugins folder, kept with the folder's mtime.
#[derive(Default)]
pub struct Rivals(RefCell<Option<(PathBuf, SystemTime, Vec<String>)>>);

impl Rivals {
    /// Names of other installed Decky plugins that also manage lsfg-vk. Read again only when a plugin is added or
    /// removed (the folder's mtime): Decky's file watcher logs every file opened in there, and the panel asks
    /// every 5 s.
    pub fn find(&self, plugin_dir: &Path) -> Vec<String> {
        let own = std::fs::canonicalize(plugin_dir).unwrap_or_else(|_| plugin_dir.to_owned());
        let Some(folder) = own.parent().map(Path::to_owned) else {
            return vec![];
        };
        let Ok(stamp) = std::fs::metadata(&folder).and_then(|m| m.modified()) else {
            return vec![];
        };
        if let Some((known, when, names)) = &*self.0.borrow()
            && *known == folder
            && *when == stamp
        {
            return names.clone();
        }
        let mut manifests: Vec<PathBuf> = std::fs::read_dir(&folder)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| !e.file_name().as_encoded_bytes().starts_with(b"."))
                    .map(|e| e.path().join("plugin.json"))
                    .filter(|p| p.symlink_metadata().is_ok())
                    .collect()
            })
            .unwrap_or_default();
        manifests.sort_by(|a, b| {
            a.as_os_str()
                .as_encoded_bytes()
                .cmp(b.as_os_str().as_encoded_bytes())
        });
        let mut found = vec![];
        for manifest in manifests {
            let dir = manifest.parent().expect("a plugin folder");
            if std::fs::canonicalize(dir).is_ok_and(|d| d == own) {
                continue;
            }
            let Ok(data) = std::fs::read(&manifest) else {
                continue; // a plugin without a readable manifest cannot be told apart, so it is not named
            };
            let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
            let Ok(Value::Object(fields)) = serde_json::from_slice::<Value>(data) else {
                continue;
            };
            if let Some(Value::String(name)) = fields.get("name")
                && RIVALS.is_match(name)
            {
                found.push(name.clone());
            }
        }
        *self.0.borrow_mut() = Some((folder, stamp, found.clone()));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::TempDir;

    #[test]
    fn libraries_come_from_libraryfolders_vdf() {
        let home = TempDir::new();
        let apps = home.0.join(".local/share/Steam/steamapps");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::write(
            apps.join("libraryfolders.vdf"),
            "\"libraryfolders\"\r\n{\r\n\t\"0\"\r\n\t{\r\n\t\t\"path\"\t\t\"/run/media/sd\"\r\n\t}\r\n\t\"1\"\t{\n\
             \t\t\"path\"\t\t\"D:\\\\Games\"\n\t}\n\t\t\"path\"\t\t\"/run/media/sd\"\n}\n",
        )
        .unwrap();
        let root = home.0.join(".local/share/Steam");
        assert_eq!(
            steam_libraries(&home.0),
            vec![
                root,
                PathBuf::from("/run/media/sd"),
                PathBuf::from("D:\\Games")
            ]
        );
    }

    #[test]
    fn lossless_scaling_without_its_dll_is_the_wrong_branch() {
        let home = TempDir::new();
        assert_eq!(
            lossless_scaling(&home.0),
            json!({"installed": false, "dll": ""})
        );
        let folder = home
            .0
            .join(".local")
            .join("share")
            .join("Steam")
            .join("steamapps")
            .join("common")
            .join("Lossless Scaling");
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(
            lossless_scaling(&home.0),
            json!({"installed": true, "dll": ""})
        );
        std::fs::write(folder.join("lsfg-vk.dll"), "").unwrap();
        assert_eq!(
            lossless_scaling(&home.0)["dll"],
            folder.join("lsfg-vk.dll").to_string_lossy().as_ref()
        );
    }

    #[test]
    fn the_running_game_is_found_by_its_reaper() {
        let proc = TempDir::new();
        let write = |pid: &str, argv: &[&str], stat: &str| {
            let dir = proc.0.join(pid);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("cmdline"), argv.join("\0") + "\0").unwrap();
            std::fs::write(dir.join("stat"), stat).unwrap();
        };
        let stat = "12 (re) ap) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 500 20";
        write(
            "12",
            &[
                "/x/reaper",
                "AppId=10",
                "--",
                "proton",
                "waitforexitandrun",
                "C:\\G\\Game.EXE",
            ],
            stat,
        );
        write(
            "13",
            &[
                "/x/reaper",
                "AppId=20",
                "--",
                "/g/run.sh",
                "--",
                "/g/native",
                "-x",
            ],
            stat,
        );
        write("9", &["/x/not-reaper", "AppId=30"], stat);
        std::fs::write(proc.0.join("stat"), "cpu 1\nbtime 1000\n").unwrap();
        assert_eq!(
            find_game("10", &proc.0),
            Some(Running {
                exe: "Game.EXE".into(),
                started: 1005.0
            })
        );
        assert_eq!(find_game("20", &proc.0).unwrap().exe, "native");
        assert_eq!(find_game("30", &proc.0), None);
        assert_eq!(find_game("1", &proc.0), None);
    }

    #[test]
    fn the_latest_using_line_wins() {
        let lines = vec![
            "(lsfg-vk) [INFO]: Using profile with name 'A' (identified via 1)".to_owned(),
            "(lsfg-vk) [INFO]: Using profile with name 'B' (x)' (identified via game.exe)".into(),
            "(lsfg-vk) [WARN]: other".into(),
        ];
        assert_eq!(
            attached_profile(&lines),
            Some(("B' (x)".into(), "game.exe".into()))
        );
        assert_eq!(attached_profile(&[]), None);
    }

    #[test]
    fn other_lsfg_managers_are_named() {
        let plugins = TempDir::new();
        for (dir, manifest) in [
            ("DeckyLS", r#"{"name": "DeckyLS"}"#),
            ("a", "\u{feff}{\"name\": \"Decky LSFG-VK\"}"),
            ("b", r#"{"name": "MAKO"}"#),
            ("c", r#"{"name": "Other"}"#),
            ("d", "[1]"),
            ("e", "broken"),
        ] {
            std::fs::create_dir_all(plugins.0.join(dir)).unwrap();
            std::fs::write(plugins.0.join(dir).join("plugin.json"), manifest).unwrap();
        }
        let rivals = Rivals::default();
        let own = plugins.0.join("DeckyLS");
        assert_eq!(rivals.find(&own), vec!["Decky LSFG-VK", "MAKO"]);
        assert_eq!(rivals.find(&own), vec!["Decky LSFG-VK", "MAKO"]);
    }
}
