# Gambeterm

Gambeterm is just a personal fork of [Muxy](https://github.com/muxy-app/muxy),
made so it can be personalised however its owner wants. It is not a product:
it takes no contributions and ships no releases. Muxy is used under the Apache
License 2.0, and its credit is kept in `LICENSE` and `NOTICE`.

It is a macOS terminal. `muxy-server` owns the terminals and projects; the
desktop app and the `muxy` CLI talk to it over a Unix socket. It is built and
installed locally, with no updater and no Linux, Windows or phone builds.

## Build

Zig 0.17.0 must be on `PATH`:

```bash
cargo build -p muxy-app -p muxy-cli -p muxy-server --release
```

## Check

```bash
cargo xcheck
cargo xtest
```

## Install

`package_app` in `scripts/build-install.py` builds the signed `Gambeterm.app`
from the release binaries, with an Apple Development identity and without
notarization.
