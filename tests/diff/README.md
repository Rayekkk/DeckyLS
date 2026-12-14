# Backend comparison with DeckyLS 1.1.0

Each case gives the Python backend of 1.1.0 and the Rust backend the same calls in the same sandbox and compares
their answers, the files they write (bytes and modes) and the programs they run. Run in WSL or Linux, Python 3.14,
with DeckyReloaded's `tests/compat/diff.py`:

```sh
git archive 1.1.0 | tar -x -C /tmp/deckyls-1.1.0   # the version in plugin.json set to the Rust build's (2.0.0)
python3.14 diff.py tests/diff/main.json --python /tmp/deckyls-1.1.0 --rust bin/backend-x86_64
```

- `main`: every method, default and extra arguments, wrong types, a user's conf.toml with other keys, parallel reads.
- `files`: an lsfg-vk 1 conf.toml and its reset, a list of installed files where one cannot be removed.
- `damaged`: a conf.toml that is not TOML (the parser's own text differs and is left out) and a damaged list of
  installed files.
- `install`: the real lsfg-vk download from builds.lsfg-vk.dev, then its removal (needs the network).

`checked_at` (the time of the update check) and the name of a `.corrupt-*` copy are left out. The running game and
the journal (`/proc`, `journalctl`) are covered by the Rust tests and on the device.

One difference on purpose: a `shortcuts.vdf` nested deeper than 64 maps (a zero-filled file after a power cut nests
thousands deep) counts as damaged, so that user's shortcuts are left out and the other games still show. 1.1.0 raised
RecursionError there and every panel call failed until the file was fixed.
