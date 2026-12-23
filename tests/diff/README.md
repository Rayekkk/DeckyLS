# Backend comparison with DeckyLS 1.1.0

Each case gives the Python backend of 1.1.0 and the Rust backend the same calls in the same sandbox and compares
their answers, the files they write (bytes and modes) and the programs they run. Run in WSL or Linux, Python 3.14,
with `tools/compare/diff.py` of a DeckyKit-RS checkout next to this repository:

```sh
git archive 1.1.0 | tar -x -C /tmp/deckyls-1.1.0   # the version in plugin.json set to the Rust build's (2.0.0)
python3.14 ../DeckyKit-RS/tools/compare/diff.py tests/diff/main.json --python /tmp/deckyls-1.1.0 --rust bin/backend-x86_64
```

- `main`: every method, with and without the optional arguments, refused ids and settings, a user's conf.toml with
  other keys, parallel reads. Arguments of a wrong type or number are in the Rust tests: the answers differ on purpose.
- `files`: an lsfg-vk 1 conf.toml and its reset, a list of installed files where one cannot be removed.
- `damaged`: a conf.toml that is not TOML (the parser's own text differs and is left out) and a damaged list of
  installed files.
- `install`: the real lsfg-vk download from builds.lsfg-vk.dev, then its removal (needs the network). 1.1.0 installs
  lsfg-vk 2.0.0, so here only the answers' form can be compared.

`checked_at` (the time of the update check), the name of a `.corrupt-*` copy, a game's `ids` and the text that refuses a
multiplier are left out (the last two differ on purpose, below). The running game and
the journal (`/proc`, `journalctl`) are covered by the Rust tests and on the device.

The panel is not compared. One of its calls differs on purpose: a game turned on in the games list is sent to `set_profile`
with `multiplier` 2, not 1. Both backends save either.

Differences on purpose:

- A `shortcuts.vdf` nested deeper than 32 maps (a zero-filled file after a power cut nests thousands deep) counts as
  damaged, so that user's shortcuts are left out and the other games still show. 1.1.0 raised RecursionError there and
  every panel call failed until the file was fixed.
- lsfg-vk 2.1.0 is the pinned release (`pinned`). The state also has `new_keys`, `lsfg4`, `own_dll` and `layer_gone`, a game's settings
  `model` and `hdr`, and conf.toml has their keys and no `pacing = "none"` once 2.1.0 is installed.
- An app manifest without `installdir`, which Steam always writes, is not a game.
- A health check of lsfg-vk that could not run, timed out or found a problem is repeated after a minute; 1.1.0 kept it
  until a restart.
- A non-Steam game's executable is one of its ids only when its profile already names it; 1.1.0 always added it. For a
  Steam game 1.1.0 ignored such a profile.
- A new profile with the name of an earlier one gets its App ID in the name.
- `global.dll` is written when Lossless Scaling is outside Steam's main library, also without a change in the panel.
- The state of a game lsfg-vk may still join says `starting`, and one whose journal could not be read `log_unread`.
- A joined game stays joined when the clock is set; 1.1.0 looked in the journal again, from the new start time.
- The journal is read on from the last read while lsfg-vk has not joined the game; 1.1.0 read it from the game's start.
- A lost list of installed files is written again when lsfg-vk's programs are those of a release DeckyLS
  installs or has installed; 1.1.0 took them for someone else's. The version in the list is corrected when another of its releases is there whole.
- lsfg-vk is not installed while a running game has it loaded, nor when conf.toml cannot be saved.
- A call with arguments of a wrong type or a wrong number of them gets `Unexpected error. Details are in the Decky log.`
  without a state. 1.1.0 refused some wrong types with the state and took others (`true` or `5.0` as an App ID); its
  answer to a wrong number, as to every unexpected error, also named the Python exception (`TypeError`).
- A setting in a profile shows as lsfg-vk reads it (`3.0` as 3, `1` as on), and one of a kind lsfg-vk refuses (`3.5`,
  `"3"`) as its default; so does a `flow_scale` of `nan` or `inf`. 1.1.0 sent the value as it was, and as the panel
  sends every setting back with a change of one, it refused each change that left a value such as `1` for a switch or
  `3.5` in place.
- A profile's name that is no text shows as no name; 1.1.0 showed it as Python writes it.
- `allow_fp16` counts as off when it is `false` or `0`, as for lsfg-vk; 1.1.0 also took empty values lsfg-vk refuses
  (`""`, `0.0`) for off.
- A list of installed files without a valid version stays in use, with an empty version; 1.1.0 went back to the
  `.last-good` copy, or had no list when there was none.
- A very small or large number is written as `1e-5`, not `1e-05`.
- The refusal of a value DeckyLS cannot write back names its TOML type (`table`, `datetime`), not Python's, and that of
  a conf.toml with another version shows the version as TOML (`"1"`, `{ major = 1 }`), not as Python writes it.
- A conf.toml without a version is refused with `(it gives no version)`, not `(version = None)`, and one that is not
  UTF-8 with `(it is not plain UTF-8 text, see line 2)`, not with the text of Python's `UnicodeDecodeError`.
