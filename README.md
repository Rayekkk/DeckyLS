<div align="center">

<img src="docs/logo.webp" alt="DeckyLS: Lossless Scaling, one tap from any game" width="760">

[![Release](https://img.shields.io/github/v/release/Rayekkk/DeckyLS?style=for-the-badge&label=release&color=C2410C&labelColor=141417)](https://github.com/Rayekkk/DeckyLS/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Rayekkk/DeckyLS/total?style=for-the-badge&label=downloads&color=15803D&labelColor=141417)](https://github.com/Rayekkk/DeckyLS/releases)
[![Engine](https://img.shields.io/badge/engine-lsfg--vk_2.0-6E40C9?style=for-the-badge&labelColor=141417)](https://lsfg-vk.dev)
[![Requires](https://img.shields.io/badge/requires-Decky_Loader-0969DA?style=for-the-badge&labelColor=141417)](https://decky.xyz)
[![License](https://img.shields.io/badge/license-BSD--3-424A53?style=for-the-badge&labelColor=141417)](#license)

**Lossless Scaling frame generation on SteamOS, for the game you are playing.**
Open the Quick Access Menu, pick 2×, play. Built on the official, unmodified lsfg-vk 2.0: no launch options, no environment variables, nothing added to your games.

[Features](#features) · [Requirements](#requirements) · [Installation](#installation) · [Quick start](#quick-start) · [Troubleshooting](#troubleshooting) · [How it works](#how-it-works) · [AI disclaimer](#ai-disclaimer)

</div>

---

## Features

[lsfg-vk](https://lsfg-vk.dev) by PancakeTAS brings Lossless Scaling's frame generation to Linux
as a Vulkan layer. Version 2.0 finds a game by its Steam App ID and reloads its settings while the
game runs, so a launch option is no longer needed. DeckyLS installs lsfg-vk, gives you one menu
for the running game and tells you whether frame generation really runs.

| Feature | What you get |
|---|---|
| **One-tap setup** | Installs the official lsfg-vk 2.0.0 from its author's site and checks it against a pinned hash |
| **One menu** | Frame generation **Off / 2× – 8×**, flow scale and performance mode for the game you are playing |
| **Compatibility options** | Folded away until a game needs them: **Force V-Sync** and **Keep the game's buffer count**, plus a global **Half precision (FP16)** switch |
| **All your games** | Every installed game in alphabetical order, Steam and non-Steam, with an On / Off switch to prepare it before you start it |
| **Live changes** | Every change reaches the running game within a second |
| **No launch options** | Your games' launch options stay untouched, so other launch-option tools keep working |
| **Honest status** | Shows whether lsfg-vk joined the game and how it found it, lsfg-vk's own health check, a missing Lossless Scaling or the wrong Steam branch |
| **Conflict warning** | Names other installed plugins that also manage lsfg-vk |
| **Your settings stay** | Profiles DeckyLS did not create are kept, and your config file is backed up before the first change |
| **Clean removal** | **Remove lsfg-vk** deletes exactly the files DeckyLS installed |

## Requirements

| Requirement | Details |
|---|---|
| System | SteamOS in Gaming Mode (or another x86_64 Linux) with [Decky Loader](https://decky.xyz) |
| Lossless Scaling | Bought and installed from [Steam](https://store.steampowered.com/app/993090/Lossless_Scaling/), switched to the **lsfg-vk** branch: **Lossless Scaling → Properties → Betas → lsfg-vk** |
| Games | Games that render through Vulkan, which includes Proton games (DirectX through DXVK or VKD3D-Proton). OpenGL games are not supported by lsfg-vk |
| Network | Once, to download lsfg-vk from `builds.lsfg-vk.dev`; GitHub for plugin updates (when Decky starts, then once a day) |

Tested on a Legion Go 2 (SteamOS, Decky Loader 3.3) with Nine Sols under Proton 11. Flatpak apps
(for example emulators from Flathub) are not supported yet.

## Installation

1. Install [Decky Loader](https://decky.xyz) if you do not already have it.
2. Download `DeckyLS-<version>.zip` from [Releases](https://github.com/Rayekkk/DeckyLS/releases).
3. In Gaming Mode, open **Quick Access Menu → Decky → Settings**, turn on **Developer mode** under
   **General**, then open **Developer**.
4. Choose **Install Plugin from ZIP**, select the archive, then open **DeckyLS** in Decky.
5. Press **Install lsfg-vk 2.0.0**.

**Rayek's store:** **About → Use Rayek's store** sets Decky's store channel to Rayek's store
(`https://decky.rayek.workers.dev`) after you confirm, so Decky's **Store** tab lists Rayek's plugins and offers
their updates. Plugins from the official store stay installed, but get no update offers while it is selected;
switch back in **Decky Settings → General → Store channel → Default**.

### Updating

**About → Check for updates** (the last row of the panel) finds a newer DeckyLS release. **Update to <version>** saves
its ZIP to your Downloads folder, checked against GitHub's size and SHA-256, and opens Decky's install window;
confirm it to update. lsfg-vk and your
game settings stay as they are. When a release comes with a newer lsfg-vk, the **lsfg-vk** section offers
**Update lsfg-vk to …**.

<a href="docs/screenshots/about.png"><img src="docs/screenshots/about.png" alt="About: credits, Rayek's store and Check for updates" width="360"></a>

### Uninstalling

Press **Remove lsfg-vk** (in the **lsfg-vk** section) and confirm first, then uninstall DeckyLS in Decky. Decky handles an update as
uninstall plus install, so the plugin never removes lsfg-vk on its own. Your game settings stay in
`~/.config/lsfg-vk/conf.toml`; delete that folder too for a full cleanup.

## Quick start

<a href="docs/screenshots/panel.png"><img src="docs/screenshots/panel.png" alt="DeckyLS in the Quick Access Menu while Katana ZERO runs at 3× with the compatibility options open" width="360"></a>

1. Open **Quick Access Menu → DeckyLS → Show games** and turn your game **On**. lsfg-vk is now
   ready in it; frame generation itself stays at 1×.
2. Start the game and open DeckyLS again. The game is at the top of the panel: choose **2×**, **3×**
   or **4×**, and adjust **Flow scale** and **Performance mode**. Every change applies live.
3. **Status** shows **On** when frame generation runs in the game.

**Off** in the game's menu stops frame generation but keeps lsfg-vk ready, so turning it on again
later works live. **Off** in the games list keeps lsfg-vk out of the game completely.

lsfg-vk joins a game when it starts. If you choose a multiplier for a game that is already running
and was never turned on in the list, restart it once.

<a href="docs/screenshots/games.png"><img src="docs/screenshots/games.png" alt="Games, expanded: every installed game in alphabetical order with an On / Off switch" width="360"></a>

| Status | Meaning |
|---|---|
| On: lsfg-vk is running in this game | Frame generation runs; the panel says how lsfg-vk recognised the game |
| Restart the game to start frame generation | The game was started before it was turned on in the games list |
| lsfg-vk uses the profile "…" for this game | Another profile matches the game first (for example one made by another tool); change that one under **Games** |
| Off | Frame generation is off for this game; choose 2×, 3× or 4× to start it |

**Tips:** frame generation needs a steady base frame rate; cap the game a little below what it
reaches (for example 40 fps for 80 fps at 2×). Lower **Flow scale** costs less GPU time, higher
follows fast motion better. **Performance mode** uses a lighter model that suits handheld GPUs.

## Troubleshooting

| What you see | What to do |
|---|---|
| "Install Lossless Scaling from Steam…" | Buy and install Lossless Scaling; lsfg-vk uses its files. **Open in the Steam Store** goes to its page |
| "In Steam, open Lossless Scaling → Properties → Betas…" | Switch Lossless Scaling to the **lsfg-vk** branch and let Steam update it. **Open Lossless Scaling in the library** goes to its page |
| Status still says restart after a restart | The game does not render through Vulkan (for example a native OpenGL game). If it has a Windows version, try it with Proton |
| "Also installed: …" | Another plugin manages lsfg-vk too (Decky LSFG-VK, MAKO). Keep only one; uninstall the other |
| "lsfg-vk is already installed by something else" | DeckyLS uses that installation. Remove it with the tool that installed it if you want DeckyLS to manage lsfg-vk |
| "…conf.toml cannot be read…" or "…is not an lsfg-vk 2 configuration…" | Press **Reset config file** under the message. DeckyLS starts a new file and keeps the old one next to it as `conf.toml.bak-deckyls`. Coming from Decky LSFG-VK, also remove `~/lsfg %command%` from your games' launch options |
| The **lsfg-vk** section shows a health-check report instead of **Healthy** | Follow what it says; it comes from lsfg-vk's own `lsfg-vk-cli healthcheck` |
| Ghosting or wobbly edges | Raise **Flow scale**, turn off **Performance mode**, or raise the base frame rate |
| The game crashes or freezes with frame generation | Open **Compatibility options**, turn on **Keep the game's buffer count** and restart the game |
| The game stutters or misbehaves only with frame generation | Try **Compatibility options → Force V-Sync** off and restart the game; turn it back on if frame pacing gets uneven |
| Download failed | Read the error and retry; nothing is installed from a failed or mismatched download |

**Reporting a problem:** include the DeckyLS version, SteamOS version, the game, whether it runs on
Proton, and what the panel says. [CHANGELOG.md](CHANGELOG.md) lists the changes in each version.

## How it works

<details>
<summary><b>lsfg-vk, its config file and the status</b></summary>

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
```

The **Games** list comes from Steam's own files, without starting anything: the app manifests in
every Steam library (internal drive and SD card) and the non-Steam shortcuts in `shortcuts.vdf`. Apps
Steam classifies as tools (Proton, Steam Linux Runtime, redistributables, launcher services such as
Ubisoft Connect Services) and Lossless Scaling itself are left out. Non-Steam games also get their
executable name (for example `"Game.exe"`) from the shortcut, or from the command line Steam
started them with. A game turned **On** in the list gets a profile with `multiplier = 1`, lsfg-vk's own
off switch: lsfg-vk joins the game at its start but generates no frames until you choose 2× or more.
**Off** in the list removes the game from its profile. lsfg-vk rejects a file without profiles, so
when the last game goes, a placeholder profile that matches no game takes its place.
Everything else in the file, including profiles from other tools, is written back unchanged and
checked by reading the result back before it replaces the file; comments are not kept, so your
original file is copied once to `conf.toml.bak-deckyls`.

lsfg-vk logs through the Steam client into the user journal. The **Status** line reads the profile
lsfg-vk picked since the game started (`journalctl --user`) and compares it with the game's
profile.

lsfg-vk is not part of the plugin. It is licensed CC BY-NC-ND 4.0, so DeckyLS never changes or
ships it: **Install lsfg-vk** downloads the author's release archive from `builds.lsfg-vk.dev`,
accepts it only if its SHA-256 matches the hash pinned in this release, refuses any entry that
would land outside `~/.local/bin`, `~/.local/lib` and `~/.local/share`, and unpacks it there as
lsfg-vk's own install guide does. The files written are recorded and removed only by **Remove
lsfg-vk**. `npm run package` refuses to build a ZIP that contains any lsfg-vk or Lossless Scaling
file.

</details>

## Development

<details>
<summary><b>Build, test and package from source</b></summary>

Requires Node.js 24 and Python 3.14.

```bash
npm ci --ignore-scripts --no-audit --no-fund
npm run typecheck      # frontend types
npm run test:frontend  # panel regression tests
npm run test:backend   # Python backend tests
npm run build          # compile the frontend
npm run package        # create artifacts/DeckyLS-<version>.zip and its .sha256
npm run check          # all of the above
```

Install the result through Decky's **Install Plugin from ZIP**. GitHub Actions runs the backend
tests on Linux and Windows and checks the frontend and the built ZIP. Steam, Decky and the download
are mocked; game sessions still need testing on the handheld (`tools/device/`: `lscall.sh` calls the
backend like the panel, `cdp.py` drives and screenshots the Steam UI).

</details>

---

## Credits

- **PancakeTAS** and the [lsfg-vk](https://lsfg-vk.dev) contributors - the frame generation layer this plugin installs and configures
- **THS** and [Lossless Scaling](https://store.steampowered.com/app/993090/Lossless_Scaling/) - the frame generation itself
- [Decky Loader](https://github.com/SteamDeckHomebrew/decky-loader) - the plugin platform

Component licenses are recorded in [NOTICE](NOTICE).

---

## License

Plugin code: BSD 3-Clause - see [LICENSE](LICENSE). lsfg-vk (CC BY-NC-ND 4.0) and Lossless
Scaling are not included and stay under their own licences. Not affiliated with PancakeTAS, THS
or Valve.

---

## AI disclaimer

This project was built with substantial help from an AI coding assistant. Most of the code,
tests and documentation were written by an AI agent (Anthropic's Claude Code) working under my
direction: I set the goal and the requirements (the official lsfg-vk only, unmodified; no launch
options; nothing redistributed that may not be; a status that never pretends), made the design
and safety decisions, reviewed the results and chose what was released.

The AI was used to:

- compare the existing Lossless Scaling plugins, find what lsfg-vk 2.0 makes possible and verify
  on the device how it picks profiles, reloads its config and logs;
- build the automated test suites (about 185 backend tests, run on Linux and Windows, and a test
  of the panel);
- audit the code for bugs, security issues and wasted work, with every finding checked by
  independent review passes and, where possible, reproduced before it was fixed;
- write the Decky plugin and this documentation.

Nothing here is untested AI output. I tested the plugin on my Legion Go 2 in Gaming Mode: the
install from the plugin, a game started with and without a profile, live changes in a running game
and the status the panel shows. Features were held back until they behaved correctly on the real
device, and the pinned SHA-256 of the lsfg-vk download (nothing is installed when it does not match)
was kept as a hard requirement.

Even so, this plugin installs lsfg-vk into your home folder and edits its config file. It is
provided as is, without warranty (see [License](#license)); use it at your own risk.
