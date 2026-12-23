// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! What is true on the device right now: Lossless Scaling's DLL, the running game, whether lsfg-vk attached to it,
//! and other plugins that also manage lsfg-vk.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::{Duration, SystemTime};

use regex::Regex;
use serde::Serialize;
use serde_json::Value;

const LS_DIR: &str = "Lossless Scaling";
/// Only the "lsfg-vk" beta branch of Lossless Scaling has it.
const LS_DLL: &str = "lsfg-vk.dll";
/// `/proc/<pid>/stat` counts in USER_HZ, which Linux fixes at 100 for user space.
const CLK_TCK: f64 = 100.0;

static USING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\(lsfg-vk\) \[INFO\]: Using profile with name '(.*)' \(identified via (.*)\)")
        .expect("a valid pattern")
});
/// Sibling plugins that install or configure lsfg-vk too; two managers of one config file confuse users.
static RIVALS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)lsfg|mako").expect("a valid pattern"));

/// Where Lossless Scaling is.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct LosslessScaling {
    pub installed: bool,
    /// Its DLL for lsfg-vk; "" while installed means the wrong Steam branch.
    pub dll: String,
}

pub fn lossless_scaling(home: &Path) -> LosslessScaling {
    let mut installed = false;
    for library in dk::steam::libraries(&dk::steam::root(home)) {
        let folder = library.join("steamapps").join("common").join(LS_DIR);
        if folder.is_dir() {
            installed = true;
            let dll = folder.join(LS_DLL);
            if dll.is_file() {
                return LosslessScaling {
                    installed,
                    dll: dll.to_string_lossy().into_owned(),
                };
            }
        }
    }
    LosslessScaling {
        installed,
        dll: String::new(),
    }
}

/// Steam's reaper for a game.
#[derive(Clone, Debug, PartialEq)]
pub struct Running {
    /// The file name of what it launched.
    pub exe: String,
    /// Its start, in seconds since the epoch; it moves when the clock is set.
    pub started: f64,
    /// Its start in ticks since the boot, which never moves; 0 when unknown.
    pub ticks: i64,
}

/// The processes, by their folders, oldest number first.
fn processes(proc: &Path) -> Vec<PathBuf> {
    let mut pids: Vec<PathBuf> = std::fs::read_dir(proc)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.file_name()
                .as_encoded_bytes()
                .first()
                .is_some_and(u8::is_ascii_digit)
        })
        .map(|e| e.path())
        .collect();
    pids.sort_by_key(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.parse::<u64>().ok())
    });
    pids
}

/// Steam's reaper for the game whose `AppId=` argument is `key`, or `None`.
pub fn find_game(key: &str, proc: &Path) -> Option<Running> {
    let key = format!("AppId={key}");
    for pid in processes(proc) {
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
            ticks: ticks(&pid).unwrap_or(0),
        });
    }
    None
}

/// Whether running Steam games have lsfg-vk loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InGames {
    No,
    /// A game started after `since` may be on its way to load it, or a game's process cannot be looked into.
    Maybe,
    Yes,
}

/// Whether a line of `maps` is lsfg-vk's layer, or code that may be it: a file mounted into Proton's container shows as
/// just "/ (deleted)" once it is removed.
fn may_be_layer(line: &str) -> bool {
    let fields: Vec<&str> = line.split_whitespace().collect();
    line.contains("liblsfg-vk-layer")
        || matches!(fields[..], [_, perms, _, _, _, "/", "(deleted)"] if perms.contains('x'))
}

/// Looks at what Steam's reapers started only: gamescope loads every Vulkan layer too. A layer whose file was removed or
/// replaced since still counts, as the game goes on with it.
pub fn in_games(proc: &Path, since: f64) -> InGames {
    let pids = processes(proc);
    let parent = |pid: &PathBuf| Some(proc.join(stat_field(pid, 1)?));
    let parents: HashMap<&PathBuf, PathBuf> =
        pids.iter().filter_map(|p| Some((p, parent(p)?))).collect();
    let is_game = |pid: &&PathBuf| {
        let cmdline = std::fs::read(pid.join("cmdline")).unwrap_or_default();
        let mut argv = cmdline.split(|b| *b == 0);
        argv.next().is_some_and(|a| a.ends_with(b"/reaper"))
            && argv.any(|a| a.starts_with(b"AppId="))
    };
    let games: HashSet<&PathBuf> = pids.iter().filter(is_game).collect();
    let mut found = InGames::No;
    for pid in &pids {
        // the numbers can be reused while they are read, so the way up may loop
        let mut line = std::iter::successors(Some(pid), |p| parents.get(p)).take(pids.len());
        let Some(game) = line.find(|p| games.contains(p)) else {
            continue;
        };
        let loaded = match std::fs::read(pid.join("maps")) {
            Ok(maps) if String::from_utf8_lossy(&maps).lines().any(may_be_layer) => InGames::Yes,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => InGames::Maybe,
            _ if started(game, proc) > since => InGames::Maybe,
            _ => InGames::No,
        };
        found = found.max(loaded);
    }
    found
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

/// A field of `/proc/<pid>/stat`, counted from the one after the program's name.
fn stat_field(pid: &Path, n: usize) -> Option<String> {
    let stat = std::fs::read(pid.join("stat")).ok()?;
    let at = stat.iter().rposition(|b| *b == b')')?;
    let field = stat[at + 1..]
        .split(|b| b.is_ascii_whitespace())
        .filter(|f| !f.is_empty())
        .nth(n)?;
    Some(std::str::from_utf8(field).ok()?.to_owned())
}

/// Process start time in ticks since the boot.
fn ticks(pid: &Path) -> Option<i64> {
    stat_field(pid, 19)?.parse().ok()
}

/// Process start time in epoch seconds (from `/proc/<pid>/stat` and the boot time), 0 when unknown.
fn started(pid: &Path, proc: &Path) -> f64 {
    let boot = std::fs::read(proc.join("stat")).ok().and_then(|stat| {
        let line = stat
            .split(|b| *b == b'\n')
            .find(|l| l.starts_with(b"btime "))?;
        let field = line.split(|b| b.is_ascii_whitespace()).nth(1)?;
        std::str::from_utf8(field).ok()?.parse::<i64>().ok()
    });
    match (ticks(pid), boot) {
        (Some(ticks), Some(boot)) => boot as f64 + ticks as f64 / CLK_TCK,
        _ => 0.0,
    }
}

/// From when to read the journal for a game that started at `started`: all of it the first time, then only what came
/// after the last read (`until`), with some overlap for lines still on their way. A clock set back starts over.
pub fn read_from(started: f64, until: Option<f64>, now: f64) -> f64 {
    match until {
        Some(until) if until <= now => started.max(until - 5.0),
        _ => started,
    }
}

/// lsfg-vk's log lines since an epoch time, or `None` when the journal could not be read; it logs through the Steam
/// client into the user journal.
pub async fn journal_since(since: f64) -> Option<Vec<String>> {
    let argv = [
        "journalctl".to_owned(),
        "--user".into(),
        "--no-pager".into(),
        "-o".into(),
        "cat".into(),
        format!("--since=@{}", since.trunc() as i64),
        "SYSLOG_IDENTIFIER=steam".into(),
    ];
    let output = dk::process::run(&argv, Duration::from_secs(10), Default::default())
        .await
        .ok()
        .filter(|output| output.returncode == 0)?;
    Some(
        output
            .stdout_text()
            .lines()
            .filter(|l| l.contains("(lsfg-vk)"))
            .map(str::to_owned)
            .collect(),
    )
}

/// The profile lsfg-vk joined a game with.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Attached {
    pub profile: String,
    /// How lsfg-vk identified the game.
    pub via: String,
}

/// What the latest "Using profile" line says.
pub fn attached_profile(lines: &[String]) -> Option<Attached> {
    lines.iter().rev().find_map(|line| {
        let found = USING.captures(line)?;
        Some(Attached {
            profile: found[1].to_owned(),
            via: found[2].to_owned(),
        })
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
    use proptest::collection::vec;
    use proptest::prelude::*;
    use serde_json::json;

    use super::*;
    use crate::service::tests::TempDir;

    #[test]
    fn lossless_scaling_without_its_dll_is_the_wrong_branch() {
        let home = TempDir::new();
        assert_eq!(lossless_scaling(&home.0), LosslessScaling::default());
        let folder = dk::steam::root(&home.0)
            .join("steamapps")
            .join("common")
            .join("Lossless Scaling");
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(
            lossless_scaling(&home.0),
            LosslessScaling {
                installed: true,
                dll: String::new()
            }
        );
        std::fs::write(folder.join("lsfg-vk.dll"), "").unwrap();
        assert_eq!(
            lossless_scaling(&home.0).dll,
            folder.join("lsfg-vk.dll").to_string_lossy()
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
                started: 1005.0,
                ticks: 500
            })
        );
        assert_eq!(find_game("20", &proc.0).unwrap().exe, "native");
        assert_eq!(find_game("30", &proc.0), None);
        assert_eq!(find_game("1", &proc.0), None);
    }

    #[test]
    fn the_journal_is_read_on_from_the_last_read() {
        assert_eq!(read_from(100.0, None, 900.0), 100.0);
        assert_eq!(read_from(100.0, Some(800.0), 900.0), 795.0);
        assert_eq!(read_from(100.0, Some(102.0), 900.0), 100.0);
        assert_eq!(read_from(100.0, Some(950.0), 900.0), 100.0); // the clock went back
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
            Some(Attached {
                profile: "B' (x)".into(),
                via: "game.exe".into()
            })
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
        // kept while nothing is added or removed: Decky logs every file opened here
        std::fs::write(plugins.0.join("c/plugin.json"), r#"{"name": "lsfg"}"#).unwrap();
        assert_eq!(rivals.find(&own), vec!["Decky LSFG-VK", "MAKO"]);
        std::thread::sleep(std::time::Duration::from_millis(50)); // the clock of file times ticks slowly
        std::fs::remove_dir_all(plugins.0.join("b")).unwrap();
        assert_eq!(rivals.find(&own), vec!["Decky LSFG-VK", "lsfg"]);
    }

    /// Not an .exe and not "--": an argument that says nothing about the game.
    fn other_arg() -> impl Strategy<Value = Vec<u8>> {
        vec(1u8.., 0..8).prop_filter("says nothing", |a| {
            a != b"--" && !a.to_ascii_lowercase().ends_with(b".exe")
        })
    }

    /// A process that is not the game: any bytes for its cmdline and stat, or neither file.
    fn other_process() -> impl Strategy<Value = Option<(Vec<u8>, Vec<u8>)>> {
        let cmdline = prop_oneof![
            vec(any::<u8>(), 0..32),
            vec(any::<u8>(), 0..32).prop_map(|b| [b"/x/reaper\0AppId=100\0".to_vec(), b].concat()),
        ];
        prop::option::of((cmdline, vec(any::<u8>(), 0..32)))
    }

    fn add_process(proc: &Path, pid: &str, files: Option<(Vec<u8>, Vec<u8>)>) {
        let dir = proc.join(pid);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some((cmdline, stat)) = files {
            std::fs::write(dir.join("cmdline"), cmdline).unwrap();
            std::fs::write(dir.join("stat"), stat).unwrap();
        }
    }

    /// `/proc/<pid>/stat` of a process with this name and start.
    fn stat_of(comm: &[u8], ticks: u64) -> Vec<u8> {
        let fields = format!(") S{} {ticks} 20 0\n", " 1".repeat(18));
        [b"12 (", comm, fields.as_bytes()].concat()
    }

    /// The folder of a plugin: any bytes Linux allows in a name.
    fn plugin_folder(n: usize, tail: &[u8]) -> std::ffi::OsString {
        #[cfg(unix)]
        return std::os::unix::ffi::OsStringExt::from_vec(
            [format!("{n}").as_bytes(), tail].concat(),
        );
        #[cfg(not(unix))]
        return format!("{n}{}", tail.len()).into();
    }

    /// A plugin.json and the rival it names.
    fn manifest() -> impl Strategy<Value = (Vec<u8>, Option<String>)> {
        let rival = (any::<String>(), "(?i)lsfg|mako", any::<String>())
            .prop_map(|(a, b, c)| format!("{a}{b}{c}"));
        let named = |name: &str| json!({"name": name}).to_string().into_bytes();
        prop_oneof![
            rival.clone().prop_map(move |n| (named(&n), Some(n))),
            (rival, any::<prop::sample::Index>()).prop_map(move |(n, cut)| {
                let mut data = named(&n);
                data.truncate(cut.index(data.len()));
                (data, None)
            }),
            vec(any::<u8>(), 0..32).prop_map(|data| (data, None)),
            (1usize..50_000).prop_map(|n| (b"{\"name\":".repeat(n), None)),
            (1usize..50_000).prop_map(|n| (b"[".repeat(n), None)),
        ]
    }

    proptest! {
        #[test]
        fn the_games_file_name_is_found_among_any_arguments(
            before in vec(other_arg(), 0..4),
            name in "[^\0/\\\\]{1,12}",
            ext in "\\.(?i)exe",
            after in vec(other_arg(), 0..4),
        ) {
            prop_assume!(name != "--" && !name.to_lowercase().ends_with(".exe"));
            let found = |last: &[u8], path: &str| {
                let mut argv: Vec<&[u8]> = vec![b"/x/reaper", b"AppId=10", b"--"];
                argv.extend(before.iter().map(Vec::as_slice));
                argv.extend([last, path.as_bytes()]);
                argv.extend(after.iter().map(Vec::as_slice));
                launched_exe(&argv)
            };
            prop_assert_eq!(found(b"--", &format!("/g/{name}")), name.clone());
            prop_assert_eq!(found(b"run", &format!("Z:\\g\\{name}{ext}")), format!("{name}{ext}"));
        }

        #[test]
        fn any_arguments_give_a_bare_file_name(cmdline in vec(any::<u8>(), 0..64)) {
            let argv: Vec<&[u8]> = cmdline.split(|b| *b == 0).collect();
            prop_assert!(!launched_exe(&argv).contains(['/', '\\']));
        }

        #[test]
        fn the_profile_is_read_from_its_line_among_any_others(
            before in vec("\\PC{0,24}|\\(lsfg-vk\\) \\[INFO\\]: Using profile with name '\\PC{0,8}", 0..4),
            name in "[^\n]{0,16}|[' ()a-z]{0,16}",
            via in "[0-9]{1,10}|[^\n']{1,12}",
            after in vec("\\PC{0,24}|\\(lsfg-vk\\) \\[INFO\\]: Using profile with name '\\PC{0,8}", 0..4),
        ) {
            let line = |name: &str, via: &str| {
                format!("(lsfg-vk) [INFO]: Using profile with name '{name}' (identified via {via})")
            };
            let lines = [vec![line("old", "1")], before, vec![line(&name, &via)], after].concat();
            prop_assert_eq!(attached_profile(&lines), Some(Attached { profile: name, via }));
        }
    }

    proptest! {
        // each case writes a few files
        #![proptest_config(ProptestConfig::with_cases(48))]

        #[test]
        fn the_game_is_found_among_any_processes(
            others in vec(other_process(), 0..4),
            comm in vec(prop::sample::select(&b") (1a\xff"[..]), 0..16),
            ticks in 0u64..1 << 40,
            boot in 0u32..,
            cut in any::<prop::sample::Index>(),
        ) {
            let proc = TempDir::new();
            for (n, files) in others.into_iter().enumerate() {
                add_process(&proc.0, &[8, 9, 11, 12][n].to_string(), files); // before and after the game
            }
            std::fs::write(proc.join("stat"), format!("cpu 1 2\nbtime {boot}\nprocesses 3\n")).unwrap();
            let cmdline = b"/x/reaper\0AppId=10\0--\0/g/native\0";
            let stat = stat_of(&comm, ticks);
            add_process(&proc.0, "10", Some((cmdline.to_vec(), stat.clone())));
            let started = f64::from(boot) + ticks as f64 / 100.0;
            prop_assert_eq!(find_game("10", &proc.0), Some(Running { exe: "native".into(), started, ticks: ticks as i64 }));
            // a stat cut short costs at most the start time
            std::fs::write(proc.join("10/stat"), &stat[..cut.index(stat.len())]).unwrap();
            prop_assert_eq!(find_game("10", &proc.0).unwrap().exe, "native");
        }

        #[test]
        fn rivals_are_named_among_any_manifests(
            plugins in vec((vec(any::<u8>(), 0..8), manifest()), 0..5),
        ) {
            let folder = TempDir::new();
            let own = folder.join("DeckyLS");
            std::fs::create_dir(&own).unwrap();
            let mut rivals = vec![];
            for (n, (tail, (data, rival))) in plugins.into_iter().enumerate() {
                let tail: Vec<u8> = tail.into_iter().filter(|b| ![0, b'/'].contains(b)).collect();
                let dir = folder.0.join(plugin_folder(n, &tail));
                std::fs::create_dir(&dir).unwrap();
                std::fs::write(dir.join("plugin.json"), data).unwrap();
                rivals.extend(rival);
            }
            prop_assert_eq!(Rivals::default().find(&own), rivals);
        }
    }
}
