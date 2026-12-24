<p><img src="docs/banner.png" alt="DeckyLS: Lossless Scaling frame generation on SteamOS" width="100%"></p>

<div align="center">

[![Release](https://img.shields.io/github/v/release/Rayekkk/DeckyLS?label=release&style=flat-square&logoColor=white&logo=github&color=C2410C)](https://github.com/Rayekkk/DeckyLS/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Rayekkk/DeckyLS/total?label=downloads&style=flat-square&logoColor=white&color=15803D&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0iI2ZmZiI%2BPHBhdGggZD0iTTkgMmg2djhoNWwtOCA4LTgtOGg1ek0zIDIwaDE4djJIM3oiLz48L3N2Zz4%3D)](https://github.com/Rayekkk/DeckyLS/releases)
[![Last commit](https://img.shields.io/github/last-commit/Rayekkk/DeckyLS?label=last%20commit&style=flat-square&logoColor=white&logo=git&color=0969DA)](https://github.com/Rayekkk/DeckyLS/commits/main)
[![License](https://img.shields.io/github/license/Rayekkk/DeckyLS?label=license&style=flat-square&logoColor=white&logo=opensourceinitiative&color=9A6700)](LICENSE)<br>
[![Tested on](https://img.shields.io/badge/tested_on-Legion_Go_2-6E40C9?style=flat-square&logoColor=white&logo=lenovo)](#requirements)
[![SteamOS 3.9.5 or newer](https://img.shields.io/badge/SteamOS-3.9.5%2B-0E7490?style=flat-square&logoColor=white&logo=steam)](#requirements)

**Lossless Scaling frame generation on SteamOS, for the game you are playing.** Open the Quick Access Menu, pick 2× and play. DeckyLS installs the official, unmodified lsfg-vk 2.1 and leaves your games' launch options alone.

[Features](#features) · [Requirements](#requirements) · [Compatibility](#compatibility) · [Installation](#installation) · [Quick start](#quick-start) · [Common problems](#common-problems) · [Documentation](#documentation)

</div>

<table align="center">
<tr>
<td align="center" width="50%"><a href="docs/screenshots/panel.png"><img src="docs/screenshots/panel.png" alt="DeckyLS while Katana ZERO runs at 3×, with model, flow scale, performance mode and status" width="340"></a><br><a href="docs/GUIDE.md#the-running-game">The game you are playing</a></td>
<td align="center" width="50%"><a href="docs/screenshots/games.png"><img src="docs/screenshots/games.png" alt="List of installed games with an On / Off switch for each" width="340"></a><br><a href="docs/GUIDE.md#games">All your games</a></td>
</tr>
</table>

## Features

| Feature | What you can do |
|---|---|
| **[lsfg-vk setup](docs/GUIDE.md#using-deckyls)** | Install the official, unmodified lsfg-vk 2.1.0 from its author's site with one button, checked against a pinned hash |
| **[2× to 8× per game](docs/GUIDE.md#the-running-game)** | Set the multiplier, flow scale and performance mode for the game you are playing. These changes reach the running game within a second |
| **[Model and HDR per game](docs/GUIDE.md#model-and-hdr)** | Choose LSFG 3.1 or LSFG 4.0, and scRGB or HDR10 for an HDR game that has problems |
| **[All your games](docs/GUIDE.md#games)** | See every installed game, Steam and non-Steam, in one list, and turn one **On** before you start it |
| **[Status](docs/GUIDE.md#the-running-game)** | See whether frame generation really runs in the game, and what to do when it does not |
| **[No launch options](docs/GUIDE.md#how-it-works)** | Keep your games' launch options as they are, so other tools that use them keep working |
| **[Compatibility options](docs/GUIDE.md#troubleshooting)** | For a game that has problems, turn on **Keep the game's buffer count** or turn off **Force V-Sync**. **Half precision (FP16)** is one switch for all games, on by default |
| **[Conflict warning](docs/GUIDE.md#troubleshooting)** | See which other installed plugins also manage lsfg-vk |
| **[Clean removal](docs/GUIDE.md#uninstalling)** | **Remove lsfg-vk** deletes exactly the files DeckyLS installed. Your own lsfg-vk profiles are kept |
| **[Updates](docs/GUIDE.md#updates)** | Get new versions through **About → Check for updates**, and newer lsfg-vk with **Update lsfg-vk to …** |

Everything is in one panel in the Quick Access Menu, and the settings live in lsfg-vk's own config file.

**Safety:** nothing is installed when the lsfg-vk download does not match its pinned SHA-256, and no file lands outside
`~/.local`. Profiles from other tools keep their settings, except where the installed lsfg-vk would refuse them, and your
config file is copied to `conf.toml.bak-deckyls` before the first change. Uninstalling DeckyLS does not remove lsfg-vk:
press **Remove lsfg-vk** first.

## Requirements

| Requirement | Details |
|---|---|
| **Device** | A SteamOS handheld with an x86_64 processor (not ARM ones such as the Odin 3). Tested on the **Legion Go 2** |
| **System** | SteamOS in Gaming Mode, tested on 3.9.5, 3.9.8 and 3.9.10 |
| **Plugin loader** | The newest stable [Decky Loader](https://decky.xyz) |
| **Lossless Scaling** | Bought and installed from [Steam](https://store.steampowered.com/app/993090/Lossless_Scaling/) |
| **Games** | Games that use Vulkan, which includes Proton games. OpenGL games and Flatpak apps do not work |

Not checked yet: non-Steam games, native Linux games that use Vulkan, and Linux systems other than SteamOS.

## Compatibility

| Game type | SteamOS | Other x86_64 Linux |
|---|:---:|:---:|
| Proton games (Vulkan, DXVK, VKD3D-Proton) | ✅ ¹ | ⚠️ |
| Native Linux games that use Vulkan | ⚠️ | ⚠️ |
| Non-Steam games | ⚠️ ² | ⚠️ |
| OpenGL games | ❌ ³ | ❌ ³ |
| Flatpak apps (for example emulators from Flathub) | ❌ | ❌ |

✅ supported · ⚠️ beta, not tested there · ➖ not needed there · ❌ not supported yet

¹ Tested on the Legion Go 2 with SteamOS 3.9.5, 3.9.8 and 3.9.10.
² Listed in **Games**. lsfg-vk joined test shortcuts on the Legion Go 2; whole games are not tested yet.
³ lsfg-vk itself does not support OpenGL.

Every condition, model and check: [Requirements in detail in the guide](docs/GUIDE.md#requirements-in-detail).

## Installation

### From Rayek's store (recommended)

1. In Gaming Mode, open **Quick Access Menu → Decky → Settings → General**.
2. Set **Store channel** to **Custom** and paste this address:

   ```
   https://decky.rayek.workers.dev
   ```

3. Open Decky's **Store** tab and install **DeckyLS**.

Plugins from the official store stay installed, but get no update offers while this channel is selected. To go back, set **Store channel** to **Default**.

### From a ZIP file

1. Download `DeckyLS-<version>.zip` from [Releases](https://github.com/Rayekkk/DeckyLS/releases/latest).
2. In **Decky → Settings → General**, turn on **Developer mode**.
3. Open **Developer**, choose **Install Plugin from ZIP** and select the file.

### Updating and uninstalling

- **Update:** open **About → Check for updates** and choose **Update to &lt;version&gt;**. Nothing is installed without your confirmation. Your game settings stay.
- **Uninstall:** press **Remove lsfg-vk** in DeckyLS first, then remove DeckyLS in **Decky Settings → Plugins**.

## Quick start

1. In Steam, open **Lossless Scaling → Properties → Betas** and choose **lsfg-vk**.
2. Open DeckyLS and press **Install lsfg-vk 2.1.0**.
3. Press **Show games** and turn your game **On**.
4. Start the game. It runs at 2×; to change that, open DeckyLS again and choose **3×**, **4×** or **Off**.
5. Check that **Status** says **On**.

Frame generation needs a steady base frame rate, so cap the game a little below what it reaches: for example 40 fps for 80 fps at 2×.

## Common problems

| What you see | What to do |
|---|---|
| "In Steam, open Lossless Scaling → Properties → Betas…" | Switch Lossless Scaling to the **lsfg-vk** branch and let Steam update it |
| "Restart the game to start frame generation" | Restart the game once. If it stays, lsfg-vk does not work in this game: it does not use Vulkan, or it is a Flatpak app |
| "Also installed: …" | Another plugin manages lsfg-vk too. Keep only one |
| The game crashes or freezes | Turn on **Compatibility options → Keep the game's buffer count** and restart the game. If it crashes before you can, see the [guide](docs/GUIDE.md#a-game-that-crashes-at-the-start) |
| "LSFG 4.0 is not in your Lossless Scaling files…" | Check that Lossless Scaling is on the **lsfg-vk** branch and let Steam update it |
| Ghosting or wobbly edges | Raise **Flow scale** or turn off **Performance mode** |

More answers are in the [full guide](docs/GUIDE.md#troubleshooting). Still stuck? [Open an issue](https://github.com/Rayekkk/DeckyLS/issues) with the game, your device, SteamOS version and plugin version.

## Documentation

- [Guide](docs/GUIDE.md): every option for [the running game](docs/GUIDE.md#the-running-game), the [games list](docs/GUIDE.md#games) and [About](docs/GUIDE.md#about)
- [Requirements in detail](docs/GUIDE.md#requirements-in-detail): game types, the Lossless Scaling branch and network use
- [Troubleshooting](docs/GUIDE.md#troubleshooting) and [what was tested](docs/GUIDE.md#what-was-tested)
- [How it works](docs/GUIDE.md#how-it-works): lsfg-vk's profiles, how the games list and the status are read, and how lsfg-vk is installed
- [Updates](docs/GUIDE.md#updates), [uninstalling](docs/GUIDE.md#uninstalling), [changelog](CHANGELOG.md)
- [Building from source](docs/GUIDE.md#development)

## AI disclosure

Most of this code was written by AI. What I tested, and what I haven't, is listed under [Requirements](#requirements), and every release is in the [changelog](CHANGELOG.md). I'm an IT engineer, I know what this code does, and I run it on my own hardware. Bugs are on me, not the AI.

## About this project

Released under [GPL-3.0-or-later](LICENSE) with [additional terms](ADDITIONAL-TERMS.md). The logo and banner are not covered by it, see [NOTICE](NOTICE), which also lists the licenses of other code. Thanks to PancakeTAS for lsfg-vk and to the other [people and projects](docs/GUIDE.md#credits) it builds on. Not affiliated with PancakeTAS, THS or Valve.
