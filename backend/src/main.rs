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

use std::path::PathBuf;
use std::rc::Rc;

use dk::json;
use dk::plugin::{Plugin, info};
use dk::rpc::{Boundary, Ready, TypedMethods};

use service::Lsfg;

/// `method` as a method of the panel: every call gets its own handle on `lsfg`. The types are those `method` works with.
fn on<A, F, Fut>(lsfg: &Rc<Lsfg>, method: F) -> impl Fn(A) -> Fut + use<A, F, Fut>
where
    F: Fn(Rc<Lsfg>, A) -> Fut,
{
    let lsfg = lsfg.clone();
    move |args| method(lsfg.clone(), args)
}

fn plugin(lsfg: Rc<Lsfg>, ready: Ready) -> Plugin {
    let rpc = Boundary::new(Some(ready.clone())).log_fails(true);
    let (boot, end) = (lsfg.clone(), lsfg.clone());
    Plugin::new()
        .rpc(
            &rpc,
            "get_state",
            &[],
            &[("appid", json!(0)), ("name", json!(""))],
            on(&lsfg, |s, shown| async move { s.get_state(shown).await }),
        )
        .rpc(
            &rpc,
            "set_profile",
            &["ids", "name", "settings"],
            &[("appid", json!(0)), ("game_name", json!(""))],
            on(&lsfg, |s, (ids, name, settings, appid, game)| async move {
                s.set_profile(ids, name, settings, (appid, game)).await
            }),
        )
        .rpc(
            &rpc,
            "set_fp16",
            &["allowed"],
            &[("appid", json!(0)), ("game_name", json!(""))],
            on(&lsfg, |s, (allowed, appid, game)| async move {
                s.set_fp16(allowed, (appid, game)).await
            }),
        )
        .rpc(
            &rpc,
            "remove_profile",
            &["ids"],
            &[("appid", json!(0)), ("game_name", json!(""))],
            on(&lsfg, |s, (ids, appid, game)| async move {
                s.remove_profile(ids, (appid, game)).await
            }),
        )
        .rpc(
            &rpc,
            "reset_config",
            &[],
            &[("appid", json!(0)), ("name", json!(""))],
            on(&lsfg, |s, shown| async move { s.reset_config(shown).await }),
        )
        .rpc(
            &rpc,
            "install_lsfg",
            &[],
            &[("appid", json!(0)), ("name", json!(""))],
            on(&lsfg, |s, shown| async move { s.install_lsfg(shown).await }),
        )
        .rpc(
            &rpc,
            "remove_lsfg",
            &[],
            &[("appid", json!(0)), ("name", json!(""))],
            on(&lsfg, |s, shown| async move { s.remove_lsfg(shown).await }),
        )
        .rpc(
            &rpc,
            "check_for_updates",
            &[],
            &[],
            on(
                &lsfg,
                |s, ()| async move { Ok(s.updates.check(true).await) },
            ),
        )
        .rpc(
            &rpc,
            "perform_update",
            &["expected_version"],
            &[],
            on(&lsfg, |s, (expected,): (String,)| async move {
                Ok(s.updates.download(&expected).await)
            }),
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
