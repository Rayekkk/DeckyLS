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
mod service;
mod status;
mod text;

use std::path::PathBuf;
use std::rc::Rc;

use dk::json;
use dk::plugin::{Plugin, info};
use dk::rpc::{Boundary, Methods, Ready, ok};
use serde_json::Value;

use service::Lsfg;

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
                async move { s.set_profile(&ids, &name, &settings, &appid, &game).await }
            },
        )
        .rpc(
            &rpc,
            "set_fp16",
            &["allowed"],
            &[a.clone(), g.clone()],
            move |[allowed, appid, game]| {
                let s = s3.clone();
                async move { s.set_fp16(&allowed, &appid, &game).await }
            },
        )
        .rpc(
            &rpc,
            "remove_profile",
            &["ids"],
            &[a.clone(), g],
            move |[ids, appid, game]| {
                let s = s4.clone();
                async move { s.remove_profile(&ids, &appid, &game).await }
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
