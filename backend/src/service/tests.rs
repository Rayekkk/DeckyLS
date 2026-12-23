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
             "model": "lsfg-3.1", "hdr": "off", "name": "", "ids": ["77", "x.exe"]}},
            {"appid": 0, "name": "78", "ids": ["78"], "settings": {"multiplier": 2, "flow_scale": 1.0,
             "performance_mode": false, "override_present_mode": true, "preserve_swapchain_image_count": false,
             "model": "lsfg-3.1", "hdr": "off", "name": "", "ids": ["78"]}},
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

fn looked_at(lsfg: &Lsfg, checked: Instant) -> bool {
    lsfg.joined.borrow().as_ref().unwrap().checked != checked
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
    let not_yet = Some(None);
    let joined = Some(joined);
    let state = |appid: &str, log: &Option<Option<status::Attached>>, ago: u64| {
        let checked = Instant::now()
            .checked_sub(Duration::from_secs(ago))
            .unwrap();
        *lsfg.joined.borrow_mut() = Some(Joined {
            key: (appid.to_owned(), 0),
            started: boot,
            log: log.clone(),
            checked,
            until: None,
        });
        let state = plugin.call("get_state", vec![json!(620), json!("G")]);
        let game = state.unwrap()["state"]["game"].clone();
        let shown = game["attached"].clone();
        if !looked_at(&lsfg, checked) {
            assert_eq!(game["log_unread"] == true, log.is_none());
        }
        (shown, looked_at(&lsfg, checked))
    };
    let shown = json!({"profile": "G", "via": "Steam App ID"});
    assert_eq!(state("620", &joined, 60), (shown.clone(), false));
    assert_eq!(state("620", &not_yet, 2), (Value::Null, false));
    assert_eq!(state("620", &None, 2), (Value::Null, false));
    assert_eq!(state("620", &not_yet, 60), (Value::Null, true));
    assert_eq!(state("10", &joined, 2), (Value::Null, true), "another game");
    // the clock was set right, which moves the boot time: it is the same game
    let moved = format!("btime {}\n", boot + 60.0);
    std::fs::write(dir.join("proc/stat"), moved).unwrap();
    assert_eq!(state("620", &joined, 60), (shown, false));
    // and what it logs from before that is still looked for
    state("620", &not_yet, 60);
    assert_eq!(lsfg.joined.borrow().as_ref().unwrap().started, boot);
    // no journalctl here
    #[cfg(windows)]
    assert_eq!(lsfg.joined.borrow().as_ref().unwrap().log, None);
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

/// The programs of lsfg-vk; in these tests the version is their content.
const PROGRAMS: [&str; 3] = [
    "bin/lsfg-vk-cli",
    "lib/liblsfg-vk-layer.so",
    "lib/liblsfg-vk-layer.x86.so",
];

/// A conf.toml from before 2.1: a profile made by hand and one DeckyLS wrote.
const BEFORE: &str = r#"version = 2

[global]
log_level = "debug"
allow_fp16 = false

[[profile]]
name = "By hand"
active_in = ["Hand.exe", "620"]
multiplier = 3
performance_mode = true
pacing = "none"

[[profile]]
name = "Nine Sols"
active_in = "1809540"
multiplier = 2
flow_scale = 0.8
performance_mode = true
override_present_mode = true
preserve_swapchain_image_count = false
"#;

/// [`BEFORE`] for 2.1, with the same picture in both games.
fn after() -> String {
    let after = BEFORE.replace("pacing = \"none\"\n", "model = \"lsfg-3.1\"\n");
    after + "model = \"lsfg-3.1\"\n"
}

fn planned(dir: &TempDir, version: &str) -> Vec<install::Planned> {
    let file = |name| {
        let content = version.as_bytes().to_vec();
        (dir.join("home/.local").join(name), content, 0o755)
    };
    PROGRAMS.map(file).into()
}

fn conf_of(dir: &TempDir) -> PathBuf {
    dir.join("home/.config/lsfg-vk/conf.toml")
}

fn text_of(dir: &TempDir) -> String {
    std::fs::read_to_string(conf_of(dir)).unwrap()
}

/// A device where DeckyLS installed this lsfg-vk, with this conf.toml.
fn installed(version: &str, conf: &str) -> (TempDir, Rc<Lsfg>, Plugin) {
    let (dir, lsfg, plugin) = parts();
    std::fs::create_dir_all(conf_of(&dir).parent().unwrap()).unwrap();
    std::fs::write(conf_of(&dir), conf).unwrap();
    let files = planned(&dir, version);
    for (path, content, _) in &files {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let files: Vec<_> = files.iter().map(|(path, _, _)| path.clone()).collect();
    let list = json!({"version": version, "files": files}).to_string();
    std::fs::write(dir.join("settings/installed.json"), list).unwrap();
    lsfg.start();
    (dir, lsfg, plugin)
}

/// Lossless Scaling's DLL for lsfg-vk, with or without LSFG 4.0.
fn put_dll(dir: &TempDir, lsfg4: bool) {
    let folder = dk::steam::root(&dir.join("home")).join("steamapps/common/Lossless Scaling");
    std::fs::create_dir_all(&folder).unwrap();
    let last = if lsfg4 { 163 } else { 100 };
    std::fs::write(folder.join("lsfg-vk.dll"), shaders::tests::dll(1..=last)).unwrap();
}

/// Whether lsfg-vk of this version takes the file, as its `lsfg-vk-cli validate` answers (compared with the real one
/// in `the_real_lsfg_vk_takes_what_these_tests_say`), and without a model that may freeze the game.
fn takes(version: &str, conf: &str) -> bool {
    let new = install::has_new_keys(version).unwrap();
    let data: toml::Table = toml::from_str(conf).unwrap();
    config::all(&data).all(|profile| {
        profile.iter().all(|(key, value)| match key.as_str() {
            "model" => new && matches!(value.as_str(), Some("default" | "lsfg-3.1")),
            "color_space" => {
                new && matches!(value.as_str(), Some("srgb" | "scrgb" | "hdr10" | "dcip3"))
            }
            "transfer_function" => {
                new && matches!(value.as_str(), Some("srgb" | "linear" | "pq" | "hlg"))
            }
            "pacing" | "pacing_mode" => match value.as_str() {
                Some("none") => !new,
                value => value == Some("vsync"),
            },
            _ => true,
        })
    })
}

/// Every layer on disk, also one of a half-done install, takes conf.toml as it is on disk.
fn layers_take_the_file(dir: &TempDir, when: &str) {
    for layer in &PROGRAMS[1..] {
        let version = std::fs::read_to_string(dir.join("home/.local").join(layer)).unwrap();
        let conf = text_of(dir);
        assert!(takes(&version, &conf), "{when}: {layer} {version}\n{conf}");
    }
}

/// `start` as it is with the real releases, whose hashes the files of these tests do not have.
fn restart(lsfg: &Lsfg) {
    lsfg.unfit.set(None); // a new process remembers no failure
    lsfg.start();
    let hashes = ["2.0.0", "2.1.0"].map(|version| (version, dk::fs::sha256(version.as_bytes())));
    let releases: Vec<_> = hashes
        .iter()
        .flat_map(|(version, hash)| PROGRAMS.map(|name| (*version, name, hash.as_str())))
        .collect();
    lsfg.recover(&releases);
    lsfg.load_config("").unwrap();
}

/// A game 1.1.0 turned on in the list is at 1x: the update and another game turned on (now at 2x) leave it there.
#[test]
fn games_set_up_in_1_1_0_keep_their_multiplier() {
    let conf = "version = 2\n\n[[profile]]\nname = 'Ready'\nactive_in = '10'\nmultiplier = 1\n\n\
        [[profile]]\nname = 'Tuned'\nactive_in = '20'\nmultiplier = 3\n";
    let (dir, lsfg, plugin) = installed("2.0.0", conf);
    lsfg.place(&planned(&dir, "2.1.0")).unwrap();
    restart(&lsfg);
    let new = settings_json(json!(2), json!(1.0));
    let reply = plugin.call("set_profile", vec![json!(["30"]), json!("New"), new]);
    assert_eq!(reply.unwrap()["ok"], true);
    let data: toml::Table = toml::from_str(&text_of(&dir)).unwrap();
    let multipliers: Vec<_> = config::all(&data)
        .map(|p| {
            (
                p["name"].as_str().unwrap(),
                p["multiplier"].as_integer().unwrap(),
            )
        })
        .collect();
    assert_eq!(multipliers, [("Ready", 1), ("Tuned", 3), ("New", 2)]);
}

/// Every step of an update to 2.1.0 cut short (`fail`): no lsfg-vk is left with a file it refuses, and the settings are
/// the same after a restart and after the update is done again.
fn an_update_that_ends_at_any_step(fail: fn(usize)) {
    let update = |lsfg: &Lsfg, dir: &TempDir| lsfg.place(&planned(dir, "2.1.0"));
    let (dir, lsfg, _plugin) = installed("2.0.0", BEFORE);
    assert_eq!(text_of(&dir), BEFORE);
    fault::record();
    update(&lsfg, &dir).unwrap();
    let steps = fault::steps().len();
    fault::clear();
    assert_eq!(text_of(&dir), after());
    let mut seen = [0; 4]; // rounds by how many programs are new
    for step in 0..steps {
        let (dir, lsfg, _plugin) = installed("2.0.0", BEFORE);
        fail(step);
        let _ = update(&lsfg, &dir);
        fault::clear();
        layers_take_the_file(&dir, &format!("step {step}"));
        restart(&lsfg);
        layers_take_the_file(&dir, &format!("step {step}, restarted"));
        let programs = PROGRAMS.map(|name| std::fs::read(dir.join("home/.local").join(name)));
        let new = programs.iter().filter(|p| p.as_ref().unwrap() == b"2.1.0");
        let new = new.count();
        seen[new] += 1;
        let version = lsfg.manifest(|m| m.version.clone());
        match new {
            0 => assert_eq!(
                (version.as_str(), text_of(&dir)),
                ("2.0.0", BEFORE.to_owned()),
                "step {step}"
            ),
            3 => assert_eq!(
                (version.as_str(), text_of(&dir)),
                ("2.1.0", after()),
                "step {step}"
            ),
            _ => assert_eq!(version, "", "step {step}"), // the panel offers the update
        }
        update(&lsfg, &dir).unwrap();
        assert_eq!(text_of(&dir), after(), "step {step}");
    }
    assert!(seen.iter().all(|n| *n > 0), "{seen:?}");
}

#[test]
fn an_update_killed_at_any_step_leaves_a_file_every_layer_takes() {
    an_update_that_ends_at_any_step(fault::kill_at_step);
}

#[test]
fn an_update_that_fails_at_any_step_leaves_a_file_every_layer_takes() {
    an_update_that_ends_at_any_step(|step| fault::fail_at_step(step, fault::ENOSPC));
}

/// Another program deletes a library of the layer or the JSON Vulkan finds it by, and leaves `lsfg-vk-cli`: the panel
/// offers to install lsfg-vk again.
#[test]
fn a_layer_that_is_gone_is_told_until_it_is_installed_again() {
    let (dir, lsfg, plugin) = installed("2.1.0", "version = 2\n");
    let gone = || shown(&plugin)["layer_gone"].clone();
    let jsons = [
        "share/vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.json",
        "share/vulkan/implicit_layer.d/VkLayer_LSFGVK_frame_generation.x86.json",
    ];
    let mut files = planned(&dir, "2.1.0");
    files.extend(jsons.map(|name| (dir.join("home/.local").join(name), b"{}".to_vec(), 0o644)));
    lsfg.place(&files).unwrap();
    assert_eq!(gone(), false);
    for layer in PROGRAMS[1..].iter().chain(&jsons) {
        std::fs::remove_file(dir.join("home/.local").join(layer)).unwrap();
        assert_eq!(gone(), true, "{layer}");
        lsfg.place(&files).unwrap();
        assert_eq!(gone(), false);
    }
    assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
    assert_eq!(gone(), false);
}

/// What is on disk under `home/.local`, as [`planned`] writes it.
fn program_versions(dir: &TempDir) -> Vec<String> {
    let read = |name| std::fs::read_to_string(dir.join("home/.local").join(name)).unwrap();
    PROGRAMS.map(read).into()
}

/// A process started this many seconds ago by `parent` (0: by nobody known), with these libraries in memory.
fn put_process(dir: &TempDir, pid: u32, parent: u32, argv: &str, ago: i64, maps: &str) {
    let process = dir.join(&format!("proc/{pid}"));
    std::fs::create_dir_all(&process).unwrap();
    std::fs::write(process.join("cmdline"), argv).unwrap();
    std::fs::write(process.join("maps"), maps).unwrap();
    let ticks = (1000 - ago) * 100;
    let stat = format!("{pid} (x) S {parent} {}{ticks} 20", "1 ".repeat(17));
    std::fs::write(process.join("stat"), stat).unwrap();
    let boot = format!("btime {}\n", now() as i64 - 1000);
    std::fs::write(dir.join("proc/stat"), boot).unwrap();
}

const REAPER: &str = "/s/reaper\0SteamLaunch\0AppId=620\0--\0/g/game\0";
const LAYER: &str = "7f00 r-xp /home/deck/.local/lib/liblsfg-vk-layer.so (deleted)\n";

/// The layer in a running game's memory reads conf.toml again when it changes, whatever is on disk by then.
#[test]
fn lsfg_vk_is_not_installed_under_a_game_that_has_it_loaded() {
    let refused = |dir: &TempDir, lsfg: &Lsfg| {
        let before = files_in(&dir.0);
        match lsfg.place(&planned(dir, "2.1.0")) {
            Ok(()) => false,
            Err(e) => {
                assert_eq!(
                    (e.name(), e.message()),
                    (install::INSTALL_ERROR, "Close the game first.")
                );
                assert!(files_in(&dir.0) == before);
                true
            }
        }
    };
    let (dir, lsfg, plugin) = installed("2.0.0", BEFORE);
    put_process(&dir, 7, 1, REAPER, 900, "");
    put_process(&dir, 8, 7, "wine\0", 900, "");
    put_process(&dir, 5, 8, "game.exe\0", 900, LAYER); // whatever game the panel shows
    assert!(refused(&dir, &lsfg));
    assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
    assert!(refused(&dir, &lsfg));
    // in Proton's container the removed file has lost its name
    let nameless = "ecb47000-ecbcf000 r-xp 00007000 103:08 23453130       / (deleted)\n";
    put_process(&dir, 5, 8, "game.exe\0", 900, nameless);
    assert!(refused(&dir, &lsfg));
    // over: gamescope, which loads every layer, does not count
    std::fs::remove_dir_all(dir.join("proc/5")).unwrap();
    put_process(&dir, 6, 1, "gamescope\0", 900, LAYER);
    assert!(!refused(&dir, &lsfg));

    // what else a game keeps of deleted files is not the layer
    let (dir, lsfg, _plugin) = installed("2.0.0", BEFORE);
    let other = "ecb40000-ecb47000 r--p 00000000 103:08 23453130       / (deleted)\n\
                 7f000000-7f001000 r-xp 00000000 00:01 2050       /memfd:wine-mapping (deleted)\n";
    put_process(&dir, 7, 1, REAPER, 900, other);
    assert!(!refused(&dir, &lsfg));

    // a game on its way may still load the old one
    let (dir, lsfg, _plugin) = installed("2.0.0", BEFORE);
    put_process(&dir, 7, 1, REAPER, 10, "");
    assert!(refused(&dir, &lsfg));
    put_process(&dir, 7, 1, REAPER, 90, "");
    assert!(!refused(&dir, &lsfg));

    // what cannot be looked into may have it too
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let (dir, lsfg, _plugin) = installed("2.0.0", BEFORE);
        put_process(&dir, 7, 1, REAPER, 900, "");
        let maps = dir.join("proc/7/maps");
        std::fs::set_permissions(&maps, PermissionsExt::from_mode(0o000)).unwrap();
        assert!(lsfg.place(&planned(&dir, "2.1.0")).is_err());
        assert_eq!(program_versions(&dir), ["2.0.0"; 3]);
    }

    // a first install, with a game started before it
    let (dir, lsfg, _plugin) = parts();
    put_process(
        &dir,
        7,
        1,
        REAPER,
        10,
        "7f00 r-xp /usr/lib/libvulkan.so.1\n",
    );
    assert!(!refused(&dir, &lsfg));
}

/// The parents in /proc are read one by one while processes come and go, so they can lead in a circle.
#[test]
fn processes_that_are_each_others_parents_are_no_game() {
    let dir = TempDir::new();
    put_process(&dir, 7, 8, "a\0", 900, LAYER);
    put_process(&dir, 8, 7, "b\0", 900, LAYER);
    assert_eq!(status::in_games(&dir.join("proc"), 0.0), InGames::No);
}

/// Neither a reaper without an App ID nor a program that only has an argument like it is a game Steam started.
#[test]
fn only_what_steams_reaper_started_as_a_game_counts() {
    let in_games = |argv: &str| {
        let dir = TempDir::new();
        put_process(&dir, 7, 1, argv, 900, LAYER);
        status::in_games(&dir.join("proc"), now() - JOIN_TIME)
    };
    assert_eq!(in_games(REAPER), InGames::Yes);
    assert_eq!(in_games("/s/reaper\0--\0/g/tool\0"), InGames::No);
    assert_eq!(in_games("/g/game\0AppId=620\0"), InGames::No);
}

/// Not the same as one that may not be looked into: a process that ends meanwhile holds nothing back.
#[test]
fn a_process_that_ended_while_it_was_read_has_nothing_loaded() {
    let dir = TempDir::new();
    put_process(&dir, 7, 1, REAPER, 900, LAYER);
    std::fs::remove_file(dir.join("proc/7/maps")).unwrap();
    let found = status::in_games(&dir.join("proc"), now() - JOIN_TIME);
    assert_eq!(found, InGames::No);
}

/// Removing 2.1 takes its keys out of conf.toml once, for whatever comes next, but not under a game that runs with it
/// or may be about to load it.
#[test]
fn removing_lsfg_vk_leaves_the_file_of_a_running_game() {
    let start = || {
        let (dir, _, plugin) = installed("2.1.0", "version = 2\n");
        put_dll(&dir, true);
        set_image(&plugin, "lsfg-3.1", "hdr10");
        put_process(&dir, 7, 1, REAPER, 900, "");
        (dir, plugin)
    };
    for (pid, parent, argv, ago, maps) in [(8, 7, "game.exe\0", 900, LAYER), (7, 1, REAPER, 10, "")]
    {
        let (dir, plugin) = start();
        let conf = text_of(&dir);
        put_process(&dir, pid, parent, argv, ago, maps);
        assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
        shown(&plugin);
        assert_eq!(text_of(&dir), conf, "started {ago} s ago");
    }

    let (dir, plugin) = start();
    let state = plugin
        .call("remove_lsfg", vec![json!(10), json!("G")])
        .unwrap()["state"]
        .clone();
    assert!(takes("2.0.0", &text_of(&dir)));
    assert_eq!(state["game"]["settings"]["hdr"], "hdr10");
}

/// An lsfg-vk DeckyLS cannot see (a layer without its program, a Flatpak extension) may be using the file.
#[test]
fn with_nothing_installed_the_file_is_the_users() {
    let (dir, lsfg, plugin) = parts();
    std::fs::create_dir_all(conf_of(&dir).parent().unwrap()).unwrap();
    let conf = "version = 2 # mine\n[[profile]]\nname = 'G'\nactive_in = '10'\nmodel = 'lsfg-3.1'\n\
                color_space = 'hdr10'\ntransfer_function = 'pq'\n[[profile]]\nactive_in = '20'\npacing = 'none'\n";
    std::fs::write(conf_of(&dir), conf).unwrap();
    lsfg.start();
    shown(&plugin);
    assert_eq!(text_of(&dir), conf);
    // the install itself makes it one for 2.1
    lsfg.place(&planned(&dir, "2.1.0")).unwrap();
    assert!(takes("2.1.0", &text_of(&dir)));
    assert_eq!(shown(&plugin)["game"]["settings"]["hdr"], "hdr10");
}

/// A file that cannot be written stops the update while the old programs are still there, also one that would only get
/// its models.
#[test]
fn a_config_that_cannot_be_saved_stops_the_update_before_the_first_program() {
    let nan = "version = 2\n[[profile]]\nname = 'G'\nactive_in = '10'\nflow_scale = nan\n";
    let (dir, lsfg, plugin) = installed("2.0.0", nan);
    let failed = lsfg.place(&planned(&dir, "2.1.0")).unwrap_err();
    assert_eq!(failed.name(), config::CONFIG_ERROR); // which install_lsfg shows
    assert_eq!(program_versions(&dir), ["2.0.0"; 3]);
    let state = shown(&plugin);
    assert_eq!(
        (&state["managed_version"], &state["error"]),
        (&json!("2.0.0"), &json!(""))
    );
    assert_eq!(text_of(&dir), nan);
}

#[cfg(unix)]
#[test]
fn a_config_folder_without_write_permission_stops_the_update_too() {
    use std::os::unix::fs::PermissionsExt;
    let conf = "version = 2\n[[profile]]\nname = 'G'\nactive_in = '10'\n";
    let (dir, lsfg, _plugin) = installed("2.0.0", conf);
    let folder = conf_of(&dir).parent().unwrap().to_owned();
    let mode = |mode| std::fs::set_permissions(&folder, PermissionsExt::from_mode(mode)).unwrap();
    mode(0o555);
    let result = lsfg.place(&planned(&dir, "2.1.0"));
    mode(0o755);
    assert!(result.unwrap_err().is_os());
    assert_eq!(program_versions(&dir), ["2.0.0"; 3]);
}

/// When only the last save fails, the panel says so and its polls finish the job.
#[test]
fn a_last_step_that_failed_is_done_by_a_later_poll() {
    let (dir, lsfg, _plugin) = installed("2.0.0", BEFORE);
    fault::record();
    lsfg.place(&planned(&dir, "2.1.0")).unwrap();
    let steps = fault::steps().len();
    fault::clear();
    let mut finished_later = 0;
    for step in 0..steps {
        let (dir, lsfg, plugin) = installed("2.0.0", BEFORE);
        fault::fail_at_step(step, fault::ENOSPC);
        let result = lsfg.place(&planned(&dir, "2.1.0"));
        fault::clear();
        if result.is_err() || text_of(&dir) == after() {
            continue;
        }
        finished_later += 1;
        assert_eq!(program_versions(&dir), ["2.1.0"; 3]);
        assert_ne!(shown(&plugin)["error"], "", "step {step}");
        lsfg.unfit.set(Instant::now().checked_sub(HEALTH_RETRY));
        assert_eq!(shown(&plugin)["error"], "", "step {step}");
        assert_eq!(text_of(&dir), after(), "step {step}");
    }
    assert!(finished_later > 0);
}

/// A game set up while an update is cut short has its settings when the update is done.
#[test]
fn a_game_set_up_between_two_releases_keeps_its_settings() {
    let (dir, lsfg, plugin) = installed("2.0.0", BEFORE);
    put_dll(&dir, true);
    lsfg.manifest(|m| m.save("", m.files.clone())).unwrap();
    set_image(&plugin, "lsfg-3.1", "hdr10");
    assert!(takes("2.0.0", &text_of(&dir)));
    lsfg.manifest(|m| m.save("2.1.0", m.files.clone())).unwrap(); // as recover does after a kill at the end
    let settings = shown(&plugin)["game"]["settings"].clone();
    assert_eq!(
        (&settings["model"], &settings["hdr"]),
        (&json!("lsfg-3.1"), &json!("hdr10"))
    );
}

/// An install that failed after its last program was replaced has the settings for 2.1 at once, not after a restart.
#[test]
fn an_install_that_fails_at_the_end_is_finished() {
    let hash = |version: &str| dk::fs::sha256(version.as_bytes());
    let hashes = [("2.0.0", hash("2.0.0")), ("2.1.0", hash("2.1.0"))];
    let of = |(version, sha): &'static (&'static str, String)| {
        PROGRAMS.map(|name| (*version, name, sha.as_str()))
    };
    let releases = Box::leak(Box::new(hashes))
        .iter()
        .flat_map(of)
        .collect::<Vec<_>>();
    let (dir, lsfg, _plugin) = installed("2.0.0", BEFORE);
    fault::record();
    lsfg.place(&planned(&dir, "2.1.0")).unwrap();
    let steps = fault::steps().len();
    fault::clear();
    let mut finished = 0;
    for step in 0..steps {
        let (dir, lsfg, plugin) = installed("2.0.0", BEFORE);
        fault::fail_at_step(step, fault::ENOSPC);
        let result = lsfg.place_or_recover(&planned(&dir, "2.1.0"), &releases);
        fault::clear();
        if result.is_ok() || program_versions(&dir) != ["2.1.0"; 3] {
            continue;
        }
        finished += 1;
        assert_eq!(shown(&plugin)["managed_version"], "2.1.0", "step {step}");
        assert_eq!(text_of(&dir), after(), "step {step}");
    }
    assert!(finished > 0);
}

/// With the files gone nothing would take 2.1's keys out any more, and the lsfg-vk of an older DeckyLS refuses them.
#[test]
fn lsfg_vk_stays_when_its_keys_cannot_be_taken_out() {
    let start = || {
        let (dir, _, plugin) = installed("2.1.0", "version = 2\n");
        put_dll(&dir, true);
        set_image(&plugin, "lsfg-3.1", "hdr10");
        (dir, plugin)
    };
    let (_dir, plugin) = start();
    fault::record();
    plugin.call("remove_lsfg", vec![]).unwrap();
    let steps = fault::steps().len();
    fault::clear();
    let mut stopped = 0;
    for step in 0..steps {
        let (dir, plugin) = start();
        fault::fail_at_step(step, fault::ENOSPC);
        let reply = plugin.call("remove_lsfg", vec![]).unwrap();
        fault::clear();
        if takes("2.0.0", &text_of(&dir)) {
            continue;
        }
        stopped += 1;
        let error = reply["error"].as_str().unwrap();
        assert!(
            error.starts_with("Could not remove lsfg-vk: "),
            "step {step}: {reply}"
        );
        assert_eq!(program_versions(&dir), ["2.1.0"; 3]);
        assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
        assert!(
            takes("2.0.0", &text_of(&dir)) && !dir.join("home/.local").join(PROGRAMS[0]).exists()
        );
    }
    assert!(stopped > 0);

    // a file DeckyLS cannot read or write back is no reason to keep lsfg-vk
    for conf in [
        "version = 1\n",
        "version = 2\n[[profile]]\nactive_in = '10'\nmodel = 'x'\nflow_scale = nan\n",
    ] {
        let (dir, _lsfg, plugin) = installed("2.1.0", conf);
        assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
        assert!(!dir.join("home/.local").join(PROGRAMS[0]).exists());
        assert_eq!(text_of(&dir), conf);
    }
}

/// lsfg-vk's own guide says to unpack a release over the old one.
#[test]
fn another_release_unpacked_over_deckylss_is_told_at_the_start() {
    let conf = "version = 2\n\n[global]\n\n[[profile]]\nname = \"G\"\nactive_in = \"10\"\ncolor_space = \"hdr10\"\n\
                transfer_function = \"pq\"\n";
    let (dir, lsfg, plugin) = installed("2.1.0", conf);
    lsfg.manifest(|m| m.save("2.0.0", m.files.clone())).unwrap();
    restart(&lsfg);
    let state = shown(&plugin);
    assert_eq!(
        (&state["managed_version"], &state["new_keys"]),
        (&json!("2.1.0"), &json!(true))
    );
    assert_eq!(text_of(&dir), conf); // no model: it was the user's choice to run it with 2.1

    let (dir, lsfg, _plugin) = installed("2.1.0", conf);
    install::install(&planned(&dir, "2.0.0")).unwrap();
    restart(&lsfg);
    assert_eq!(lsfg.manifest(|m| m.version.clone()), "2.0.0");
    layers_take_the_file(&dir, "2.0.0 over 2.1.0");

    // one damaged program is no other release: the list stays, and so do the settings
    let (dir, lsfg, _plugin) = installed("2.1.0", conf);
    std::fs::write(dir.join("home/.local").join(PROGRAMS[2]), "?").unwrap();
    restart(&lsfg);
    assert_eq!(lsfg.manifest(|m| m.version.clone()), "2.1.0");
    assert_eq!(text_of(&dir), conf);
}

/// A profile that names no model runs with LSFG 4.0 on 2.1, and still does after 2.1 was removed and installed again.
#[test]
fn the_same_version_installed_again_changes_no_model() {
    for in_game in [false, true] {
        let conf = "version = 2\n[[profile]]\nname = 'G'\nactive_in = '10'\n";
        let (dir, lsfg, plugin) = installed("2.1.0", conf);
        put_dll(&dir, true);
        let model = || shown(&plugin)["game"]["settings"]["model"].clone();
        assert_eq!(model(), "lsfg-4.0");
        lsfg.place(&planned(&dir, "2.1.0")).unwrap();
        assert_eq!(model(), "lsfg-4.0");
        put_process(&dir, 7, 1, REAPER, 900, if in_game { LAYER } else { "" });
        assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
        std::fs::remove_dir_all(dir.join("proc/7")).unwrap();
        lsfg.place(&planned(&dir, "2.1.0")).unwrap();
        assert_eq!(model(), "lsfg-4.0", "in a game: {in_game}");
    }
}

/// lsfg-vk takes the first of two profiles for one game, so the order is a choice of its own.
#[test]
fn two_profiles_for_one_game_keep_their_own_settings() {
    let conf = "version = 2\n[[profile]]\nname = 'SDR'\nactive_in = '10'\nmodel = 'lsfg-3.1'\n[[profile]]\n\
                name = 'HDR'\nactive_in = '10'\nmodel = 'lsfg-3.1'\ncolor_space = 'hdr10'\ntransfer_function = 'pq'\n";
    let (dir, lsfg, plugin) = installed("2.1.0", conf);
    assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
    assert!(takes("2.0.0", &text_of(&dir)));
    lsfg.place(&planned(&dir, "2.1.0")).unwrap();
    let read = |text: &str| toml::from_str::<toml::Table>(text).unwrap();
    assert_eq!(read(&text_of(&dir))["profile"], read(conf)["profile"]);
}

/// With nothing installed the settings wait in parked.json, but not those of a game removed from the panel.
#[test]
fn a_game_removed_while_nothing_is_installed_starts_afresh() {
    let (dir, _lsfg, plugin) = installed("2.1.0", "version = 2\n");
    put_dll(&dir, true);
    set_image(&plugin, "lsfg-3.1", "hdr10");
    let ids = shown(&plugin)["game"]["ids"].clone();
    assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
    let settings = || vec![ids.clone(), json!("G"), settings_json(json!(2), json!(1))];
    let hdr = || shown(&plugin)["game"]["settings"]["hdr"].clone();
    assert_eq!(plugin.call("set_profile", settings()).unwrap()["ok"], true);
    assert_eq!(hdr(), "hdr10");
    assert_eq!(
        plugin.call("remove_profile", vec![ids.clone()]).unwrap()["ok"],
        true
    );
    assert_eq!(plugin.call("set_profile", settings()).unwrap()["ok"], true);
    assert_eq!(hdr(), "off");
}

/// What 2.0.0 cannot take is only in parked.json, so it is read at every start, from its good copy when it is damaged.
#[test]
fn parked_settings_outlive_a_restart_and_a_damaged_file() {
    let conf = "version = 2\n[[profile]]\nname = 'G'\nactive_in = '10'\n";
    let (dir, lsfg, plugin) = installed("2.0.0", conf);
    let hdr = || shown(&plugin)["game"]["settings"]["hdr"].clone();
    assert_eq!(hdr(), "off");
    let parked = r#"{"10": {"color_space": "hdr10", "transfer_function": "pq"}}"#;
    std::fs::write(dir.join("settings/parked.json"), "[]").unwrap();
    std::fs::write(dir.join("settings/parked.json.last-good"), parked).unwrap();
    lsfg.start();
    assert_eq!(hdr(), "hdr10");
}

/// A user who deletes conf.toml starts afresh.
#[test]
fn parked_settings_go_with_the_file() {
    let conf = "version = 2\n[[profile]]\nname = 'G'\nactive_in = '10'\ncolor_space = 'hdr10'\n\
                transfer_function = 'pq'\n";
    let (dir, lsfg, plugin) = installed("2.1.0", conf);
    assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
    assert!(!lsfg.parked.borrow().is_empty());
    std::fs::rename(conf_of(&dir), dir.join("aside")).unwrap();
    // not while an update is under way
    lsfg.manifest(|m| m.save("", vec!["x".into()])).unwrap();
    shown(&plugin);
    assert!(!lsfg.parked.borrow().is_empty());
    lsfg.manifest(install::Manifest::clear).unwrap();
    // nor for a file that is there and cannot be read
    std::fs::create_dir(conf_of(&dir)).unwrap();
    shown(&plugin);
    assert!(!lsfg.parked.borrow().is_empty());
    std::fs::remove_dir(conf_of(&dir)).unwrap();
    shown(&plugin);
    assert!(lsfg.parked.borrow().is_empty());
    lsfg.start();
    assert!(lsfg.parked.borrow().is_empty());
}

/// A file written by DeckyLS 1.1.0, with keys of the user's own.
#[test]
fn a_file_from_1_1_0_gets_the_old_model_and_loses_what_2_1_refuses() {
    let released = include_str!("../testdata/conf-1.1.0.toml").replace("\r\n", "\n");
    let (dir, lsfg, _plugin) = installed("2.0.0", &released);
    lsfg.place(&planned(&dir, "2.1.0")).unwrap();
    let model = "model = \"lsfg-3.1\"\n";
    let expected = released.replace("pacing = \"none\"\n", model);
    let expected = expected.replace(
        "preserve_swapchain_image_count = false\n",
        &format!("preserve_swapchain_image_count = false\n{model}"),
    );
    let read = |text: &str| toml::from_str::<toml::Table>(text).unwrap();
    assert_eq!(read(&text_of(&dir)), read(&expected));
}

/// Give the game 10 this model and HDR as the panel does; the state after it.
fn set_image(plugin: &Plugin, model: &str, hdr: &str) -> Value {
    let mut settings = settings_json(json!(2), json!(1));
    settings["performance_mode"] = json!(true);
    settings["model"] = json!(model);
    settings["hdr"] = json!(hdr);
    let args = vec![json!(["10"]), json!("G"), settings, json!(10), json!("G")];
    let answer = plugin.call("set_profile", args).unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    answer["state"].clone()
}

fn shown(plugin: &Plugin) -> Value {
    let state = plugin.call("get_state", vec![json!(10), json!("G")]);
    state.unwrap()["state"].clone()
}

/// LSFG 4.0 without its shaders freezes a game: 3.1 is written while the DLL has none, and the choice is kept.
#[test]
fn a_dll_that_loses_lsfg_4_puts_the_game_on_3_1_until_it_is_back() {
    let start = || {
        let (dir, lsfg, plugin) = installed(
            "2.1.0",
            "version = 2\n[global]\n[[profile]]\nactive_in = 'x'\n",
        );
        put_dll(&dir, true);
        let state = set_image(&plugin, "lsfg-4.0", "hdr10");
        assert_eq!(
            (&state["new_keys"], &state["lsfg4"]),
            (&json!(true), &json!(true))
        );
        (dir, lsfg, plugin)
    };
    let model = |dir: &TempDir| {
        let data = config::load(&conf_of(dir)).unwrap();
        config::profile(&data, 1)["model"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (dir, lsfg, plugin) = start();
    assert_eq!(model(&dir), "default"); // never "lsfg-4.0": the DLL can change just before the game starts
    put_dll(&dir, false);
    *lsfg.error.borrow_mut() = "Could not download lsfg-vk".into(); // no other failure is in the way
    let state = shown(&plugin);
    assert_eq!(
        (state["lsfg4"].clone(), model(&dir).as_str()),
        (json!(false), "lsfg-3.1")
    );
    assert_eq!(state["game"]["settings"]["model"], "lsfg-4.0");
    assert_eq!(state["game"]["settings"]["performance_mode"], true);
    assert_eq!(state["error"], "Could not download lsfg-vk");
    // another setting changed meanwhile, and a restart
    let state = set_image(&plugin, "lsfg-4.0", "off");
    assert_eq!(state["game"]["settings"]["model"], "lsfg-4.0");
    assert_eq!(model(&dir), "lsfg-3.1");
    lsfg.start();
    assert_eq!(shown(&plugin)["game"]["settings"]["model"], "lsfg-4.0");
    put_dll(&dir, true);
    lsfg.start();
    assert_eq!(model(&dir), "default");
    // 3.1 chosen while it was gone is what stays
    put_dll(&dir, false);
    set_image(&plugin, "lsfg-3.1", "off");
    put_dll(&dir, true);
    assert_eq!(shown(&plugin)["game"]["settings"]["model"], "lsfg-3.1");
    assert_eq!(model(&dir), "lsfg-3.1");

    let (dir, lsfg, _plugin) = start();
    put_dll(&dir, false);
    fault::record();
    lsfg.start();
    let steps = fault::steps().len();
    assert!(steps > 1);
    for step in 0..steps {
        let (dir, lsfg, plugin) = start();
        put_dll(&dir, false);
        fault::kill_at_step(step);
        lsfg.start();
        fault::clear();
        lsfg.unfit.set(None); // a new process remembers no failure
        lsfg.start();
        assert_eq!(model(&dir), "lsfg-3.1", "step {step}");
        let settings = shown(&plugin)["game"]["settings"].clone();
        assert_eq!(
            (&settings["model"], &settings["hdr"]),
            (&json!("lsfg-4.0"), &json!("hdr10")),
            "step {step}"
        );
    }
}

/// Lossless Scaling on an SD card that is out, or not mounted yet when the plugin starts: nobody looks again when it is
/// back, so the game keeps its model.
#[test]
fn a_dll_out_of_reach_changes_no_model() {
    let (dir, lsfg, plugin) = installed("2.1.0", "version = 2\n");
    let card = dir.join("Lossless Scaling");
    let dll = card.join("lsfg-vk.dll").to_string_lossy().into_owned();
    std::fs::create_dir(&card).unwrap();
    std::fs::write(&dll, shaders::tests::dll(1..=163)).unwrap();
    let conf = format!("version = 2\n[global]\ndll = '{dll}'\n");
    std::fs::write(conf_of(&dir), conf).unwrap();
    set_image(&plugin, "lsfg-4.0", "off");
    let before = text_of(&dir);
    assert!(before.contains("model = \"default\"\n"));
    std::fs::rename(&card, dir.join("out")).unwrap();
    lsfg.start();
    assert_eq!(text_of(&dir), before);
    let state = shown(&plugin);
    assert_eq!(state["lsfg4"], false);
    assert_eq!(state["game"]["settings"]["model"], "lsfg-4.0");
    assert_eq!(text_of(&dir), before);
    // a forced 4.0 may freeze the game when the card is back with other files
    std::fs::write(conf_of(&dir), before.replace("default", "lsfg-4.0")).unwrap();
    lsfg.start();
    assert!(text_of(&dir).contains("model = \"lsfg-3.1\"\n"));
}

/// The DLL conf.toml names is the one lsfg-vk uses, whatever Steam has. A forced 4.0 of the user's own is as dangerous.
#[test]
fn the_dll_the_user_named_is_the_one_that_counts() {
    let (dir, _, plugin) = installed("2.1.0", "version = 2\n");
    put_dll(&dir, true);
    std::fs::write(dir.join("mine.dll"), shaders::tests::dll(1..=100)).unwrap();
    let mine = dir.join("mine.dll").to_string_lossy().into_owned();
    let conf = format!(
        "version = 2\n[global]\ndll = '{mine}'\n[[profile]]\nname = 'G'\nactive_in = '10'\nmodel = 'LSFG-4.0'\n"
    );
    std::fs::write(conf_of(&dir), conf).unwrap();
    let state = shown(&plugin);
    assert_eq!(state["lsfg4"], false);
    assert_eq!(state["game"]["settings"]["model"], "lsfg-4.0");
    assert!(text_of(&dir).contains("model = \"lsfg-3.1\"\n"));
    std::fs::write(dir.join("mine.dll"), shaders::tests::dll(1..=163)).unwrap();
    let state = shown(&plugin);
    assert_eq!([&state["lsfg4"], &state["own_dll"]], [true, true]);
    assert!(text_of(&dir).contains("model = \"LSFG-4.0\"\n"));
    std::fs::remove_file(dir.join("mine.dll")).unwrap();
    assert_eq!(shown(&plugin)["own_dll"], false);
    std::fs::write(conf_of(&dir), "version = 2\n").unwrap();
    assert_eq!(shown(&plugin)["own_dll"], false);
}

/// An older DeckyLS puts 2.0.0 back, or the user takes lsfg-vk out first: the file has none of the new keys then, and
/// they are back with the next update.
#[test]
fn going_back_to_2_0_0_keeps_the_choices_for_the_next_update() {
    let (dir, lsfg, plugin) = installed("2.0.0", BEFORE);
    lsfg.place(&planned(&dir, "2.1.0")).unwrap();
    put_dll(&dir, true);
    set_image(&plugin, "lsfg-4.0", "scrgb");
    let with_4 = text_of(&dir);
    assert!(with_4.ends_with(
        "model = \"default\"\ncolor_space = \"scrgb\"\ntransfer_function = \"linear\"\n"
    ));

    lsfg.manifest(|m| m.save("2.0.0", m.files.clone())).unwrap();
    install::install(&planned(&dir, "2.0.0")).unwrap();
    lsfg.start();
    layers_take_the_file(&dir, "2.0.0 again");
    assert!(text_of(&dir).contains("pacing = \"none\"\n"));
    let state = shown(&plugin);
    assert_eq!(
        (&state["new_keys"], &state["lsfg4"]),
        (&json!(false), &json!(false))
    );
    lsfg.place(&planned(&dir, "2.1.0")).unwrap();
    assert_eq!(text_of(&dir), with_4);

    assert_eq!(plugin.call("remove_lsfg", vec![]).unwrap()["ok"], true);
    assert!(takes("2.0.0", &text_of(&dir)) && takes("2.1.0", &text_of(&dir)));
    lsfg.place(&planned(&dir, "2.1.0")).unwrap();
    assert_eq!(text_of(&dir), with_4);
}

/// Profiles written for 2.1 are the user's: one that names no model is shown as lsfg-vk runs it, and stays.
#[test]
fn a_file_made_for_2_1_is_not_changed() {
    let conf = "version = 2 # mine\n[[profile]]\nname = 'G'\nactive_in = '10'\ncolor_space = 'hdr10'\n\
                transfer_function = 'hlg'\n[[profile]]\nactive_in = '20'\nflow_scale = nan\n";
    let (dir, _, plugin) = installed("2.1.0", conf);
    let model = || shown(&plugin)["game"]["settings"]["model"].clone();
    assert_eq!(model(), "lsfg-3.1");
    put_dll(&dir, true);
    assert_eq!(model(), "lsfg-4.0");
    assert_eq!(shown(&plugin)["game"]["settings"]["hdr"], "custom");
    assert_eq!(text_of(&dir), conf);
    assert_eq!(shown(&plugin)["error"], "");
}

/// Somebody else's lsfg-vk that does not say its version: nothing is known, so nothing is changed or added.
#[test]
fn an_unknown_lsfg_vk_gets_no_new_keys_and_loses_none() {
    let (dir, _, plugin) = parts();
    let cli = dir.join("home/.local/bin/lsfg-vk-cli");
    std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
    std::fs::write(&cli, "?").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&cli, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(conf_of(&dir).parent().unwrap()).unwrap();
    let conf = "version = 2\n[[profile]]\nname = 'M'\nactive_in = '5'\nmodel = 'lsfg-3.1'\npacing = 'none'\n";
    std::fs::write(conf_of(&dir), conf).unwrap();
    assert_eq!(shown(&plugin)["new_keys"], false);
    assert_eq!(text_of(&dir), conf);
    set_image(&plugin, "lsfg-4.0", "hdr10");
    let text = text_of(&dir);
    assert!(
        text.contains("model = \"lsfg-3.1\"\npacing = \"none\"\n"),
        "{text}"
    );
    assert_eq!(
        text.matches("model").count() + text.matches("color_space").count(),
        1
    );
}

/// The first `count` of the panel's 192 choices, for both versions and with and without LSFG 4.0:
/// (version, conf.toml). 24 have every model, HDR, performance mode and Off or on.
fn every_file(count: usize) -> Vec<(&'static str, String)> {
    let mut files = vec![];
    for (version, lsfg4) in [("2.0.0", true), ("2.1.0", false), ("2.1.0", true)] {
        let (dir, _, plugin) = installed(version, BEFORE);
        put_dll(&dir, lsfg4);
        for n in 0..count {
            let bit = |at: u32| (n / 3) >> at & 1 == 1;
            let hdr = ["off", "scrgb", "hdr10"][n % 3];
            let settings = json!({
                "multiplier": if bit(2) { 8 } else { 1 }, "flow_scale": if bit(5) { 1.0 } else { 0.25 },
                "performance_mode": bit(1), "override_present_mode": bit(3),
                "preserve_swapchain_image_count": bit(4),
                "model": if bit(0) { "lsfg-4.0" } else { "lsfg-3.1" },
                "hdr": hdr,
            });
            let args = vec![
                json!(["1809540"]),
                json!("G"),
                settings.clone(),
                json!(1809540),
            ];
            let state = plugin.call("set_profile", args).unwrap()["state"].clone();
            if version == "2.1.0" {
                for (key, value) in settings.as_object().unwrap() {
                    assert_eq!(&state["game"]["settings"][key], value, "{key}");
                }
            }
            files.push((version, text_of(&dir)));
        }
    }
    files
}

#[test]
fn lsfg_vk_takes_the_file_after_every_choice() {
    for (version, conf) in every_file(24) {
        assert!(takes(version, &conf), "{version}\n{conf}");
        assert!(!conf.contains("lsfg-4.0"));
    }
}

/// Run it when the pinned version changes: in WSL, with each release unpacked in a folder named after its version.
#[cfg(unix)]
#[test]
#[ignore = "needs the real programs: DECKYLS_RELEASES=<folder with 2.0.0/bin/lsfg-vk-cli and 2.1.0/bin/lsfg-vk-cli>"]
fn the_real_lsfg_vk_takes_what_these_tests_say() {
    let releases = PathBuf::from(std::env::var_os("DECKYLS_RELEASES").unwrap());
    let dir = TempDir::new();
    let path = dir.join("conf.toml");
    let real = |version: &str, conf: &str| {
        std::fs::write(&path, conf).unwrap();
        let cli = releases.join(version).join("bin/lsfg-vk-cli");
        let mut command = std::process::Command::new(cli);
        let command = command.args(["validate", "-c"]).arg(&path);
        let output = command.env_clear().env("HOME", &dir.0).output().unwrap();
        String::from_utf8_lossy(&output.stderr).contains("The configuration file is valid.")
    };
    for (version, conf) in every_file(192) {
        assert!(real(version, &conf), "{version}\n{conf}");
    }
    let head = "version = 2\n[global]\n[[profile]]\nname = 'G'\nactive_in = '1'\n";
    let lines = [
        "",
        "model = 'default'",
        "model = 'lsfg-3.1'",
        "model = 'x'",
        "pacing = 'none'",
        "pacing_mode = 'none'",
        "pacing = 'vsync'",
        "color_space = 'dcip3'",
        "color_space = 'x'",
        "transfer_function = 'hlg'",
        "transfer_function = 'x'",
    ];
    for line in lines {
        let conf = format!("{head}{line}\n");
        for version in ["2.0.0", "2.1.0"] {
            assert_eq!(
                real(version, &conf),
                takes(version, &conf),
                "{version} {line}"
            );
        }
    }
}
