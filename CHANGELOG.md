# Changelog

All notable changes to DeckyLS, newest first.

## [2.0.1] - 2026-12-25

### 🔧 Changed

- **Memory:** the plugin takes about 25 MB less on Decky Loader 4.0.0.

## [2.0.0] - 2026-12-24

### ✨ Added

- **Games:** choose the model of each game, LSFG 3.1 or LSFG 4.0. LSFG 4.0 needs less GPU time than 3.1 at 3× and 4× and
  more at 2×, and has no performance mode. It can be chosen when your Lossless Scaling files have it.
- **Games:** HDR for each game, Off, scRGB or HDR10, under **Compatibility options**. It is only for HDR games that have
  problems with frame generation; most look the same with every choice.
- **Updates:** **Update channel** in About, Stable or Beta. Beta also offers test versions before their full release.

### 🔧 Changed

**lsfg-vk**

- Version 2.1.0 is installed instead of 2.0.0. **Update lsfg-vk to 2.1.0** updates an earlier one when no game is
  running; every game stays on LSFG 3.1 with its settings.
- lsfg-vk is not installed while a game has it loaded, nor when its config file cannot be saved. It is not removed when a
  disk error keeps that file from being saved.

**Panel**

- A game you turn on in the games list starts with frame generation at 2×, instead of only being ready for it. Games that
  are already on keep their multiplier.
- When lsfg-vk's config file cannot be read, gives no version or is not plain text, the message says so in plain words.
- The status of a game lsfg-vk has not joined says so when lsfg-vk or Lossless Scaling's files are missing, instead of
  asking for a restart. It also says what it means when a restart did not help, and that Flatpak apps are not supported.
- New hints: turn a game on in the list before you start it, choose 2× for a game that is only ready, **Off** in that
  list forgets the game's settings, and remove lsfg-vk before you uninstall DeckyLS.
- The message of an unexpected error no longer names an internal error type.

**Plugin**

- The license is GPL-3.0-or-later with additional terms instead of BSD 3-Clause; older versions keep theirs.
- The backend is a native program instead of Python. Settings, installed lsfg-vk files and every function in the panel
  are kept.
- Offered for x86_64 devices only, the only ones lsfg-vk runs on.

### 🐛 Fixed

**Panel**

- A failed check of lsfg-vk, or a problem it found that is fixed since, no longer stays in the panel until the plugin
  restarts; lsfg-vk is asked again after a minute.
- When DeckyLS's list of the lsfg-vk files it installed is lost or damaged, the list is made again, so lsfg-vk can
  still be updated and removed. Another version or build of lsfg-vk is still left alone.
- When another program deletes files of lsfg-vk that DeckyLS installed, the panel says so and offers to install it
  again, instead of still saying "Healthy".
- A running Steam game whose lsfg-vk profile names its executable shows that profile instead of Off.
- Changing a game set above 8× in another tool says to choose 2× to 8× first, instead of only that it was rejected.
- A change that could not be saved says so even when another one succeeds at the same moment, and **Half precision
  (FP16)** then goes back to where it was.
- A choice from a list or an answer to a question no longer closes **Compatibility options** and the games list.

**Games**

- A setting written by hand in lsfg-vk's config file shows as lsfg-vk reads it (`1` as on), and one of a kind lsfg-vk
  refuses as its default, so the game's other settings can be changed in the panel again.
- Frame generation works with Lossless Scaling on an SD card or in another Steam library, also when it is moved there
  after the games were set up.
- The status no longer asks for a restart while a game is still starting or when Steam's log cannot be read, and stays
  On when the console's clock is corrected.
- Two games with the same title, or non-Steam games with executables of the same name, no longer get each other's
  settings. Where games with one title already do, change any setting of each while it runs, then restart it. Where games
  with one executable name do, turn both off and on again in the games list; this forgets their settings.
- A game that its files name only by number, such as Dead Cells (`appid_588650`), has its name from Steam in the list.

**Plugin**

- A damaged Steam shortcuts file (for example one left full of zeros by a power cut) no longer stops the panel from
  loading; only the shortcuts in that file are left out.

## [1.1.0] - 2026-12-08

### ✨ Added

- **Updates:** a new version is found by itself (when Decky starts, then once a day) and shown in a green banner at
  the top of the plugin.
- **Updates:** Decky's own update badge and **Update** button appear for the plugin, whichever store is selected.

### 🔧 Changed

- **Updates:** **Update to &lt;version&gt;** downloads the release and opens Decky's install window; no more installing
  the ZIP by hand.

### 🐛 Fixed

- **Plugin:** stopping or reloading the plugin no longer sometimes spins the CPU at 100% for 5 s until Decky kills it.

## [1.0.1] - 2026-10-31

### ✨ Added

- **Panel:** a Reset config file button when lsfg-vk's config file is from an older plugin or cannot be read; the old file is kept as a backup.

## [1.0.0] - 2026-10-30

### ✨ Added

- **Plugin:** initial release.
