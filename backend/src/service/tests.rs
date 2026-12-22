// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

use dk::fs::fault;
use dk::plugin::Plugin;
use dk::rpc::Ready;

use super::*;
use crate::plugin;

/// A folder of its own for each test, removed afterwards.
pub(crate) struct TempDir(pub PathBuf);

impl TempDir {
    pub(crate) fn new() -> Self {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("deckyls-test-{}-{n}", std::process::id()));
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
        async move { lsfg.change(apply, String::new(), &(0, String::new())).await }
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
        let settings = Settings {
            multiplier,
            ..Settings::default()
        };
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
fn settings_are_checked_and_flow_rounded_to_two_decimals() {
    let with = |multiplier, flow_scale| {
        checked(Settings {
            multiplier,
            flow_scale,
            ..Settings::default()
        })
    };
    // ties to even on the exact binary value, as DeckyLS 1.x rounded
    for (flow, rounded) in [(0.755, 0.76), (0.625, 0.62), (0.335, 0.34), (1.0, 1.0)] {
        assert_eq!(with(3, flow).unwrap().flow_scale, rounded);
    }
    assert_eq!(with(9, 0.2), Err(TOO_MANY));
    for (multiplier, flow) in [(0, 1.0), (-1, 1.0), (2, 0.2), (2, 1.1), (2, f64::NAN)] {
        assert_eq!(with(multiplier, flow), Err(INVALID));
    }
    let ids = |list: &[&str]| valid_ids(&list.iter().map(|i| (*i).to_owned()).collect::<Vec<_>>());
    assert!(ids(&["1", "a.exe"]));
    assert!(ids(&["é".repeat(128).as_str()]));
    assert!(ids(&["1"; 8]));
    assert!(!ids(&[]));
    assert!(!ids(&[""]));
    assert!(!ids(&["é".repeat(129).as_str()]));
    assert!(!ids(&["1"; 9]));
}

/// The panel sends every setting back with a change of one: those written by hand must survive that.
#[test]
fn a_change_of_one_setting_keeps_the_others_as_lsfg_vk_reads_them() {
    let (dir, plugin) = set_up();
    let conf = dir.join("home/.config/lsfg-vk/conf.toml");
    std::fs::create_dir_all(conf.parent().unwrap()).unwrap();
    let text = "version = 2\n[global]\nallow_fp16 = 0\n[[profile]]\nname = 'G'\nactive_in = '10'\nmultiplier = 3.0\n\
                flow_scale = nan\nperformance_mode = 1\noverride_present_mode = 0\n";
    std::fs::write(&conf, text).unwrap();
    let state = plugin
        .call("get_state", vec![json!(10), json!("G")])
        .unwrap()["state"]
        .clone();
    assert_eq!(state["allow_fp16"], false);
    let shown = &state["game"]["settings"];
    let mut settings = settings_json(shown["multiplier"].clone(), shown["flow_scale"].clone());
    for key in ["performance_mode", "override_present_mode"] {
        settings[key] = shown[key].clone();
    }
    settings["preserve_swapchain_image_count"] = json!(true);
    let answer = plugin
        .call("set_profile", vec![json!(["10"]), json!("G"), settings])
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(
        std::fs::read_to_string(&conf).unwrap(),
        "version = 2\n\n[global]\nallow_fp16 = 0\n\n[[profile]]\nname = \"G\"\nactive_in = \"10\"\nmultiplier = 3\n\
         flow_scale = 1.0\nperformance_mode = true\noverride_present_mode = false\n\
         preserve_swapchain_image_count = true\n"
    );
}

#[test]
fn ids_and_app_ids_that_name_no_game_change_and_show_nothing() {
    let (dir, plugin) = set_up();
    for ids in [json!([]), json!([""]), json!(vec!["1"; 9])] {
        let settings = settings_json(json!(2), json!(1));
        let refused = plugin
            .call("set_profile", vec![ids, json!("G"), settings])
            .unwrap();
        assert_eq!(refused["ok"], false);
        assert_eq!(refused["error"], INVALID);
        assert_eq!(refused["state"]["games"], json!([]));
    }
    assert_eq!(files_in(&dir.join("home")), vec![]);
    for appid in [0, -1] {
        let state = plugin.call("get_state", vec![json!(appid), json!("G")]);
        let state = state.unwrap()["state"].clone();
        assert_eq!(state["game"], Value::Null, "{appid}");
        assert_eq!(state["config_error"], "");
    }
}

/// The panel's code never sends these; the config file stays as it is.
#[test]
fn arguments_of_a_wrong_type_or_number_change_nothing() {
    let (dir, plugin) = set_up();
    let mut extra = settings_json(json!(2), json!(1));
    extra["x"] = json!(1);
    let mut missing = settings_json(json!(2), json!(1));
    missing.as_object_mut().unwrap().remove("performance_mode");
    let set = |settings: Value| ("set_profile", vec![json!(["10"]), json!("G"), settings]);
    for (method, args) in [
        set(extra),
        set(missing),
        set(settings_json(json!(2.0), json!(1))),
        set(settings_json(json!(true), json!(1))),
        (
            "set_profile",
            vec![json!(["10"]), json!(5), settings_json(json!(2), json!(1))],
        ),
        ("set_profile", vec![]),
        ("set_fp16", vec![json!("no")]),
        ("remove_profile", vec![json!("10")]),
        ("get_state", vec![json!(5.0)]),
        ("get_state", vec![json!(true), json!(["odd"])]),
        ("get_state", vec![json!(1), json!("a"), json!(3)]),
        ("perform_update", vec![]),
        ("check_for_updates", vec![json!(1)]),
    ] {
        let answer = plugin.call(method, args).unwrap();
        assert_eq!(answer, json!({"ok": false, "error": dk::rpc::UNEXPECTED}));
    }
    assert_eq!(files_in(&dir.join("home")), vec![]);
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
        conf.contains("name = \"Game\"\nactive_in = \"10\"\nmultiplier = 3\nflow_scale = 0.5\n"),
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
    let refused = plugin.call("remove_profile", vec![json!([])]).unwrap();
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
        .call("get_state", vec![json!(77), json!("A game")])
        .unwrap()["state"]
        .clone();
    assert_eq!(
        state["games"],
        json!([
            {"appid": 0, "name": "77", "ids": ["77", "x.exe"], "settings": {"multiplier": 4, "flow_scale": 1.0,
             "performance_mode": false, "override_present_mode": true, "preserve_swapchain_image_count": false,
             "name": "", "ids": ["77", "x.exe"]}},
            {"appid": 0, "name": "78", "ids": ["78"], "settings": {"multiplier": 2, "flow_scale": 1.0,
             "performance_mode": false, "override_present_mode": true, "preserve_swapchain_image_count": false,
             "name": "", "ids": ["78"]}},
        ])
    );
    assert_eq!(state["game"]["name"], "A game");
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
    let text = "version = 2\n[[profile]]\nname = 'A'\nactive_in = ['2147483649', 'launcher.exe']\n";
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
    let text = "version = 2\n[[profile]]\nname = 'Mine'\nactive_in = 'Game.exe'\nmultiplier = 3\n";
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
    let joined = Some(status::Attached {
        profile: "G".to_owned(),
        via: "Steam App ID".to_owned(),
    });
    // what a state shows as joined, and whether it looked in the journal, for what was remembered before
    let state = |appid: &str, attached: &Option<status::Attached>, ago: u64| {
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
    std::fs::set_permissions(&cli, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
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
