# DeckyLS guide

Everything that does not fit in the [README](../README.md). New here? Start with [Installation](../README.md#installation) and [Quick start](../README.md#quick-start).

**Use it:** [Every option](#using-deckyls) · [Troubleshooting](#troubleshooting) · [Updates](#updates)<br>
**Go deeper:** [What was tested](#what-was-tested) · [How it works](#how-it-works) · [Development](#development) · [Credits](#credits)

## Using DeckyLS

[lsfg-vk](https://lsfg-vk.dev) by PancakeTAS brings Lossless Scaling's frame generation to Linux
as a Vulkan layer. Since version 2.0 it finds a game by its Steam App ID and reloads its settings while the
game runs, so a launch option is no longer needed. DeckyLS installs lsfg-vk, gives you one menu
for the running game and tells you whether frame generation really runs.

| Feature | What you get |
|---|---|
| **One-tap setup** | Installs the official lsfg-vk 2.1.0 from its author's site and checks it against a pinned hash |
| **One menu** | Frame generation **Off / 2× – 8×**, flow scale and performance mode for the game you are playing |
| **Model and HDR** | LSFG 3.1 or LSFG 4.0, and scRGB or HDR10 for an HDR game that has problems |
| **Compatibility options** | Folded away until a game needs them: **Force V-Sync**, **Keep the game's buffer count** and **HDR**, plus a global **Half precision (FP16)** switch |
| **All your games** | Every installed game in alphabetical order, Steam and non-Steam, with an On / Off switch: a game you turn **On** starts at 2× |
| **Live changes** | The multiplier, flow scale, model, performance mode and HDR reach the running game within a second |
| **No launch options** | Your games' launch options stay untouched, so other launch-option tools keep working |
| **Honest status** | Shows whether lsfg-vk joined the game and how it found it, lsfg-vk's own health check, a missing Lossless Scaling or the wrong Steam branch |
| **Conflict warning** | Names other installed plugins that also manage lsfg-vk |
| **Your settings stay** | Profiles DeckyLS did not create are kept until you turn their game **Off** in the games list, and your config file is backed up before the first change |
| **Clean removal** | **Remove lsfg-vk** deletes exactly the files DeckyLS installed |

### Requirements in detail

| Requirement | Details |
|---|---|
| System | SteamOS in Gaming Mode (or another x86_64 Linux, not tested yet) with the newest stable [Decky Loader](https://decky.xyz) |
| Lossless Scaling | Bought and installed from [Steam](https://store.steampowered.com/app/993090/Lossless_Scaling/), switched to the **lsfg-vk** branch: **Lossless Scaling → Properties → Betas → lsfg-vk** |
| Games | Games that render through Vulkan, which includes Proton games (DirectX through DXVK or VKD3D-Proton). OpenGL games are not supported by lsfg-vk |
| Network | Once, to download lsfg-vk from `builds.lsfg-vk.dev`; GitHub for plugin updates (when Decky starts, then once a day) |

Flatpak apps (for example emulators from Flathub) are not supported yet.

### The running game

<a href="screenshots/panel.png"><img src="screenshots/panel.png" alt="DeckyLS in the Quick Access Menu while Katana ZERO runs at 3×, with model, flow scale, performance mode and status" width="360"></a>

The game you are playing is at the top of the panel. Choose **2×**, **3×** or **4×** and adjust **Flow
scale** and **Performance mode**; every change applies live. **Status** shows **On** when frame
generation runs in the game.

| Status | Meaning |
|---|---|
| On: lsfg-vk is running in this game | Frame generation runs; the panel says how lsfg-vk recognised the game |
| Waiting for lsfg-vk to join the game | The game started less than a minute ago and lsfg-vk is not in it yet |
| Restart the game to start frame generation | The game was started before it was turned on in the games list. If this stays after a restart, see [Troubleshooting](#troubleshooting) |
| lsfg-vk is not installed | Press **Install lsfg-vk** at the top of the panel, then restart the game |
| Some of lsfg-vk's files are missing | Another program deleted them. Close the game, press **Install lsfg-vk … again** in the **lsfg-vk** section and start the game |
| Steam's log cannot be read | Frame generation may run or not: DeckyLS learns it from that log. It tries again while the panel is open |
| Lossless Scaling's files for lsfg-vk are missing | Follow **Setup** at the top of the panel, then restart the game |
| lsfg-vk uses the profile "…" for this game | Another profile matches the game first (for example one made by another tool); change that one under **Games** |
| Off | Frame generation is off for this game; choose 2×, 3× or 4× to start it |

**Tips:** frame generation needs a steady base frame rate; cap the game a little below what it
reaches (for example 40 fps for 80 fps at 2×). Lower **Flow scale** costs less GPU time, higher
follows fast motion better. **Performance mode** uses a lighter model that suits handheld GPUs.

### Model and HDR

These two need lsfg-vk 2.1. With an older one, press **Update lsfg-vk to …** in the **lsfg-vk** section, with no game
running. If something else installed your lsfg-vk, DeckyLS has no such button: update it with the tool that installed it.

**Model** is **LSFG 3.1** until you change it, also after the update, so your games look the same as before.
**LSFG 4.0** is the newer model. It has no performance mode: that switch is off limits while 4.0 is chosen and comes
back as you left it with 3.1. Which one costs less GPU time depends on the multiplier. Measured on the Legion Go 2
at 1920×1200, flow scale 100% and 35 W, in milliseconds:

| | LSFG 4.0 | LSFG 3.1 | LSFG 3.1 with performance mode |
|---|:---:|:---:|:---:|
| 2× | 4.64 | 3.05 | 1.62 |
| 3× | 5.01 | 5.23 | 2.64 |
| 4× | 5.42 | 7.49 | 3.66 |

LSFG 4.0 comes with Lossless Scaling's **lsfg-vk** branch in Steam. When your files do not have it, the panel says so
and **LSFG 4.0** cannot be chosen: update Lossless Scaling, or choose the branch again under **Lossless Scaling →
Properties → Betas**. A game set to 4.0 whose files lose it, for example after a change of branch, runs on 3.1 until they
are back and you open DeckyLS; your choice is kept.

**HDR** is under **Compatibility options**. Use it only when a game with HDR turned on has problems with frame generation:
choose the format the game sends, **scRGB** or **HDR10**, or try both, since lsfg-vk cannot tell on SteamOS. It changes only
how the added frames are calculated, and most games look the same with every choice. **Off** is for every other game.
**Custom** shows when the config file has another pair of `color_space` and `transfer_function`, written by hand.

### Games

<a href="screenshots/games.png"><img src="screenshots/games.png" alt="Games, expanded: every installed game in alphabetical order with an On / Off switch" width="360"></a>

Open **Show games** and turn a game **On** before you start it. It then starts with frame generation at 2×, which you
can change while it runs. Games that are already on keep their multiplier. One that says **Ready** was turned on in
DeckyLS 1.1.0 or earlier, or set to **Off** in its menu: it generates no frames until you choose 2× or more.

**Off** in the game's menu stops frame generation but keeps lsfg-vk ready, so turning it on again
later works live. **Off** in the games list keeps lsfg-vk out of the game completely and forgets the
game's settings: turned **On** again, it starts with the default ones.

lsfg-vk joins a game when it starts. If you choose a multiplier for a game that is already running
and was never turned on in the list, restart it once.

### About

<a href="screenshots/about.png"><img src="screenshots/about.png" alt="About: credits, Rayek's store and Check for updates" width="360"></a>

**About** shows the version, author and licenses, and checks for [updates](#updates).

**Use Rayek's store** (in **About**) sets Decky's store channel to Rayek's store (`https://decky.rayek.workers.dev`)
after you confirm, so Decky's **Store** tab lists Rayek's plugins and offers their updates. Plugins from
the official store stay installed, but get no update offers while it is selected; switch back in
**Decky Settings → General → Store channel → Default**.

## Troubleshooting

| What you see | What to do |
|---|---|
| "Install Lossless Scaling from Steam…" | Buy and install Lossless Scaling; lsfg-vk uses its files. **Open in the Steam Store** goes to its page |
| "In Steam, open Lossless Scaling → Properties → Betas…" | Switch Lossless Scaling to the **lsfg-vk** branch and let Steam update it. **Open Lossless Scaling in the library** goes to its page |
| Status still says restart after a restart | The game does not render through Vulkan (for example a native OpenGL game), or it is a Flatpak app, which is not supported. If an OpenGL game has a Windows version, try it with Proton |
| "Also installed: …" | Another plugin manages lsfg-vk too (Decky LSFG-VK, MAKO). Keep only one; uninstall the other |
| "Installed by something else." in the **lsfg-vk** section | DeckyLS uses that installation. Remove it with the tool that installed it if you want DeckyLS to manage lsfg-vk |
| "…conf.toml cannot be read…" or "…is not an lsfg-vk 2 configuration…" | Press **Reset config file** under the message. DeckyLS starts a new file and keeps the old one next to it as `conf.toml.bak-deckyls`, or with a number at the end (`.2`, `.3`) when there is an earlier copy; the highest number is the newest. Coming from Decky LSFG-VK, also remove `~/lsfg %command%` from your games' launch options |
| "LSFG 4.0 is not in your Lossless Scaling files…" | Let Steam update Lossless Scaling on the **lsfg-vk** branch; see [Model and HDR](#model-and-hdr). The game runs on LSFG 3.1 until then. If your `conf.toml` has a `dll` line of your own, that file is the one that counts: replace it or remove the line |
| Wrong colors, too dark or washed out, with frame generation in an HDR game | Try the formats under **Compatibility options → HDR**. In a game without HDR choose **Off** |
| "Close the game first." | A running game still has the old lsfg-vk loaded, which cannot read the new settings. Close every game, then install or update lsfg-vk |
| The **lsfg-vk** section shows a health-check report instead of **Healthy** | Follow what it says; it comes from lsfg-vk's own `lsfg-vk-cli healthcheck` |
| Ghosting or wobbly edges | Raise **Flow scale**, turn off **Performance mode**, or raise the base frame rate |
| The game crashes or freezes with frame generation | Open **Compatibility options**, turn on **Keep the game's buffer count** and restart the game. If it crashes before you can, see [below](#a-game-that-crashes-at-the-start) |
| The game stutters or misbehaves only with frame generation | Try **Compatibility options → Force V-Sync** off and restart the game; turn it back on if frame pacing gets uneven |
| Download failed | Read the error and retry; nothing is installed from a failed or mismatched download |

### A game that crashes at the start

A game's options are in the panel only while it runs. When it crashes with frame generation before you can reach them:

1. Under **Games**, turn the game **Off**. This forgets its settings and keeps lsfg-vk out of it.
2. Start the game, open DeckyLS and choose **2×**. Frame generation does not start yet.
3. Turn on **Compatibility options → Keep the game's buffer count** and restart the game.

### Reporting a problem

Include the DeckyLS version, SteamOS version, the game, whether it runs on
Proton, and what the panel says. [CHANGELOG.md](../CHANGELOG.md) lists the changes in each version.

## Updates

**About → Check for updates** (the last row of the panel) finds a newer DeckyLS release. **Update to &lt;version&gt;** saves
its ZIP to your Downloads folder, checked against GitHub's size and SHA-256, and opens Decky's install window;
confirm it to update. lsfg-vk and your
game settings stay as they are. When a release comes with a newer lsfg-vk, the **lsfg-vk** section offers
**Update lsfg-vk to …**. Before you press it, also close games you started outside Steam: DeckyLS does not see those.

**Update channel** says which versions are offered: **Stable**, the default, only full releases; **Beta** also test
versions such as `2.1.0-pre.1` before their full release. Back on **Stable** you keep the installed version until a
newer full release is out.

**Check automatically**, on by default, looks for a new version when Decky starts and then once a day; turn it off and
DeckyLS asks GitHub only when you press **Check for updates**. **Hide update banner** removes the green banner at the top
of the panel; updates still show in **About** and in Decky's plugin list.

**Going back to an older DeckyLS, such as 1.1.0:** close your games and press **Remove lsfg-vk** first, then install the older DeckyLS and let it install its
own lsfg-vk. lsfg-vk 2.0.0 refuses the whole config file when it finds the model or HDR settings in it; **Remove
lsfg-vk** takes them out and keeps them for the next time, but not while a game runs with lsfg-vk. Non-Steam games you change in
the older version start with the default model and without HDR after you update again.

### Uninstalling

Press **Remove lsfg-vk** (in the **lsfg-vk** section) and confirm first, then uninstall DeckyLS in Decky. Decky handles an update as
uninstall plus install, so the plugin never removes lsfg-vk on its own. Your game settings stay in
`~/.config/lsfg-vk/conf.toml`, and each game's model and HDR in `parked.json` in DeckyLS's settings folder
(`~/homebrew/settings/DeckyLS`), ready for the next install. Delete both folders too for a full cleanup.

## What was tested

Console: Legion Go 2 on SteamOS 3.9.5. I tested DeckyLS in
Gaming Mode with a range of Proton games, including Nine Sols and Katana ZERO: the install from the
plugin, games started with and without a profile, live changes in a running game and the status the
panel shows.

Version 2.0.0 was checked on the Legion Go 2 with SteamOS 3.9.8 and Decky Loader 4.0.0: the update from
1.1.0, removing and installing lsfg-vk, and Katana ZERO started at 1× and switched to 3× while it ran.
lsfg-vk also joined two test shortcuts by their App ID, a Windows program in Proton and a native Vulkan
demo.

It was checked again with SteamOS 3.9.10 and Decky Loader 4.0.0: the update from 1.1.0 and that of lsfg-vk from 2.0.0
to 2.1.0, and Katana ZERO with the multiplier, the model and the HDR format changed while it ran. lsfg-vk was removed
with and without a running game and installed again, which is refused until the game is closed. The panel asks for
nothing while the Quick Access Menu is closed, and **Update channel** was switched to Beta and back. The console slept
twice for about 20 s while Katana ZERO ran at 3×: the game went on at the same frame rate, and a change to 2× still
reached it.

On the same setup, Katana ZERO turned on in the games list started at 2×, and the steps for
[a game that crashes at the start](#a-game-that-crashes-at-the-start) started it with its buffer count kept. Without
Lossless Scaling's `lsfg-vk.dll` the game ran without frame generation and the status said why; with the same file named
as `dll` in the config file, frame generation ran again.

The config files DeckyLS writes for 192 combinations of the panel's settings, with every model, HDR format and switch,
were checked with the `lsfg-vk-cli validate` of lsfg-vk 2.0.0 and 2.1.0.

lsfg-vk 2.1.0 was checked on the Legion Go 2: the update from 2.0.0, Katana ZERO at 2× and 3× with the model switched
between LSFG 3.1 and 4.0 while it ran, and Ori and the Will of the Wisps in HDR10 with both models, without errors. In
Marvel's Spider-Man Remastered in HDR10 both models looked equally good to me, and all three HDR choices the same.

Only simulated, in automated tests and in a sandbox on a PC: an install cut short at each of its steps, one without a
network, and damaged or unreadable config files. There is no Beta release yet, so installing one was not tried.

Not tested yet: a game that uses scRGB, whole play sessions of non-Steam and native Linux games, Lossless Scaling on an
SD card, and Linux systems other than SteamOS.

Nothing is installed when the lsfg-vk download does not match its pinned SHA-256. The backend's automated
tests run on Linux and Windows, and the panel has its own tests. Since 2.0.0 the backend is a native
program; its answers and the files it writes were compared with those of 1.1.0, the last version in
Python, on the same inputs.

DeckyLS installs lsfg-vk into your home folder and edits its config file. It is provided as is, without
warranty (see [LICENSE](../LICENSE)); use it at your own risk.

## How it works

lsfg-vk is a Vulkan layer. When a game starts, it reads `~/.config/lsfg-vk/conf.toml` and looks
for a profile whose `active_in` matches the game: its Steam App ID, its executable or its process
name. It then watches the file and reloads it whenever it changes.

DeckyLS writes one profile per game:

```toml
[[profile]]
name = "Nine Sols"
active_in = "1809540"
multiplier = 2
flow_scale = 1.0
performance_mode = true
model = "lsfg-3.1"
```

`model` is `"default"` for LSFG 4.0: lsfg-vk then takes 4.0 when Lossless Scaling's `lsfg-vk.dll` has its shaders and
3.1 when not. Forcing 4.0 without them freezes a game, so DeckyLS looks for them in the DLL first and writes
`"lsfg-3.1"` when it has none. While the DLL is out of reach, such as on an SD card that is out, `"default"` stays. HDR adds `color_space` and `transfer_function`: `"scrgb"` and `"linear"`, or `"hdr10"`
and `"pq"`. An lsfg-vk older than 2.1 refuses a file with any of these three keys, and 2.1 refuses `pacing = "none"`, so
DeckyLS keeps what the installed version does not take in its own `parked.json` and puts it back when it can. The update
to 2.1 gives every profile without a `model` the one it had until then, LSFG 3.1.

The **Games** list comes from Steam's own files, without starting anything: the app manifests in
every Steam library (internal drive and SD card) and the non-Steam shortcuts in `shortcuts.vdf`. Apps
Steam classifies as tools (Proton, Steam Linux Runtime, redistributables, launcher services such as
Ubisoft Connect Services) and Lossless Scaling itself are left out. Every game is matched by its App ID, non-Steam
games too. A profile that names the game's executable (for example `"Game.exe"`, made by hand or by
DeckyLS 1.x) is shown and changed as that game's. A game turned **On** in the list gets a profile with `multiplier = 2`.
**Off** in the game's menu writes `multiplier = 1`, lsfg-vk's own off switch: lsfg-vk joins the game at its start but
generates no frames until you choose 2× or more.
**Off** in the list removes the game from its profile. lsfg-vk rejects a file without profiles, so
when the last game goes, a placeholder profile that matches no game takes its place.
Everything else in the file, including profiles from other tools, is written back unchanged, apart from the keys
the installed lsfg-vk would refuse and the missing `model` (see above). The result is checked by reading it back before it
replaces the file. The path of Lossless Scaling's
`lsfg-vk.dll` is added when it is installed outside Steam's main library, such as on an SD card, because
lsfg-vk does not look there; DeckyLS does this by itself when it starts or the panel is open. Two games with one title get profiles with different names, because lsfg-vk
tells them apart by name when the file changes. Comments are not kept, so your
original file is copied once to `conf.toml.bak-deckyls`.

lsfg-vk logs through the Steam client into the user journal. The **Status** line reads the profile
lsfg-vk picked since the game started (`journalctl --user`) and compares it with the game's
profile.

The backend is a native program written in Rust (`bin/backend-x86_64`). Under Decky Loader,
`main.py` only starts it; the `lsfg_*.py` and `dk_*.py` files are only placeholders for the updater of
DeckyLS 1.x, which requires them.

lsfg-vk is not part of the plugin. It is licensed CC BY-NC-ND 4.0, so DeckyLS never changes or
ships it: **Install lsfg-vk** downloads the author's release archive from `builds.lsfg-vk.dev`,
accepts it only if its SHA-256 matches the hash pinned in this release, refuses any entry that
would land outside `~/.local/bin`, `~/.local/lib` and `~/.local/share`, and unpacks it there as
lsfg-vk's own install guide does. The files written are recorded and removed only by **Remove
lsfg-vk**. When that record is lost, DeckyLS makes it again if the programs in `~/.local` are exactly the
ones of a release it has installed, and corrects the version in it when you unpacked another of these releases yourself; any other lsfg-vk is left alone. `npm run package` refuses to build a ZIP that contains any lsfg-vk or Lossless Scaling
file.

## Development

Requires Node.js 24, Rust through rustup (the toolchain and both musl targets are pinned in
`backend/rust-toolchain.toml`) and Python 3.14.

```bash
npm ci --ignore-scripts --no-audit --no-fund
npm run typecheck      # frontend types
npm run test:frontend  # panel regression tests
npm run test:backend   # the panel calls only methods the backend has
npm run test:rust      # backend: format, clippy, tests (Windows and WSL), cargo deny
npm run build          # compile the frontend and the backend (bin/backend-x86_64)
npm run package        # create artifacts/DeckyLS-<version>.zip and its .sha256
npm run check          # all of the above
```

The code shared with my other Decky plugins comes from [DeckyKit-RS](https://github.com/Rayekkk/DeckyKit-RS) at one
tag, named in `package.json`, `backend/Cargo.toml` and `.github/workflows/`. `main.py`, `rollup.config.js` and a few
files in `backend/` and `tests/` are its copies.

Install the result through Decky's **Install Plugin from ZIP**. GitHub Actions runs the backend
tests on Linux and checks the frontend and the built ZIP. Steam, Decky and the download
are mocked; game sessions still need testing on the handheld (`tools/device/`: `lscall.sh` calls the
backend like the panel, `cdp.py` drives and screenshots the Steam UI).

## Credits

- **PancakeTAS** and the [lsfg-vk](https://lsfg-vk.dev) contributors - the frame generation layer this plugin installs and configures
- **THS** and [Lossless Scaling](https://store.steampowered.com/app/993090/Lossless_Scaling/) - the frame generation itself
- [Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader) - the plugin platform

Component licenses are recorded in [NOTICE](../NOTICE).

lsfg-vk (CC BY-NC-ND 4.0) and Lossless Scaling are not included and stay under their own licenses.
