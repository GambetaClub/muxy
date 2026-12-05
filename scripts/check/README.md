# Checks

Each check starts the release `muxy-app` on a throwaway profile, drives it with the `muxy` CLI, screenshots its window and prints one PASS or FAIL line. Exit 0 pass, 1 fail, 2 setup error. Screenshots and crops land in `target/check/<name>/`. Build the app first with `cargo build -p muxy-app -p muxy-cli -p muxy-server --release`.

- `scripts/check/claude-icons.sh ['["Font"]']`: PASS means the Nerd Font icons claude prints (U+F074, U+F10C, U+F418) each render differently from the missing-glyph box. With no argument it uses the app's default font; `'["Menlo"]'` must FAIL.
- `scripts/check/kitty.sh`: PASS means a direct kitty image and a unicode-placeholder image both draw in their cells and the `a=q` query answers OK.
- `scripts/latency/run-all --rounds 5 -n 100 label=WINDOW_ID ...`: typing latency table. It focuses and types into each window, so run it only with nobody at the machine. `scripts/check/build.sh` builds the Swift helpers into `target/`.
