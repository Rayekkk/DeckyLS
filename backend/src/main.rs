// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! DeckyLS - Lossless Scaling frame generation (official lsfg-vk 2) for the game you are playing.
//!
//! lsfg-vk is a Vulkan layer that picks its profile by Steam App ID or executable and reloads its config file in
//! running games. So DeckyLS only installs lsfg-vk and edits that file: no launch options, no environment variables.
//! Answers and files are those of DeckyLS 1.x (Python), so settings and the panel carry over; the differences on
//! purpose are in tests/diff/README.md.

mod config;
mod games;
mod install;
mod service;
mod shaders;
mod status;

use std::path::PathBuf;
use std::rc::Rc;

use dk::json;
use dk::plugin::{Plugin, info};
use dk::rpc::{Boundary, Ready, TypedMethods, on};
use dk::update::Channel;

use service::Lsfg;

fn plugin(lsfg: Rc<Lsfg>, ready: Ready) -> Plugin {
    let rpc = Boundary::new(Some(ready.clone())).log_fails(true);
    let (boot, end) = (lsfg.clone(), lsfg.clone());
    Plugin::new()
        .rpc(
            &rpc,
            "get_state",
            &[],
            &[("appid", json!(0)), ("name", json!(""))],
            on(&lsfg, Lsfg::get_state),
        )
        .rpc(
            &rpc,
            "set_profile",
            &["ids", "name", "settings"],
            &[("appid", json!(0)), ("game_name", json!(""))],
            on(&lsfg, Lsfg::set_profile),
        )
        .rpc(
            &rpc,
            "set_fp16",
            &["allowed"],
            &[("appid", json!(0)), ("game_name", json!(""))],
            on(&lsfg, Lsfg::set_fp16),
        )
        .rpc(
            &rpc,
            "remove_profile",
            &["ids"],
            &[("appid", json!(0)), ("game_name", json!(""))],
            on(&lsfg, Lsfg::remove_profile),
        )
        .rpc(
            &rpc,
            "reset_config",
            &[],
            &[("appid", json!(0)), ("name", json!(""))],
            on(&lsfg, Lsfg::reset_config),
        )
        .rpc(
            &rpc,
            "install_lsfg",
            &[],
            &[("appid", json!(0)), ("name", json!(""))],
            on(&lsfg, Lsfg::install_lsfg),
        )
        .rpc(
            &rpc,
            "remove_lsfg",
            &[],
            &[("appid", json!(0)), ("name", json!(""))],
            on(&lsfg, Lsfg::remove_lsfg),
        )
        .rpc(
            &rpc,
            "check_for_updates",
            &[],
            &[("channel", json!("stable"))],
            on(&lsfg, |s, (channel,): (Channel,)| async move {
                Ok(s.updates.check_in(channel, true).await)
            }),
        )
        .rpc(
            &rpc,
            "perform_update",
            &["expected_version"],
            &[("channel", json!("stable"))],
            on(
                &lsfg,
                |s, (expected, channel): (String, Channel)| async move {
                    Ok(s.updates.download_from(channel, &expected).await)
                },
            ),
        )
        .on_main(move || async move {
            boot.start();
            ready.set(); // even after a failure: the calls then answer with an error instead of hanging
        })
        // Nothing else runs in the background; close() never waits for the network.
        .on_unload(move || async move { end.updates.close() })
        // Decky runs this on every plugin update too (uninstall + install), so lsfg-vk stays; "Remove lsfg-vk"
        // in the panel is the full cleanup.
        .on_uninstall(|| async { info!("uninstall/update: leaving lsfg-vk installed") })
}

fn main() {
    dk::plugin::relay_if_asked(); // first: under Decky Loader main runs twice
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
