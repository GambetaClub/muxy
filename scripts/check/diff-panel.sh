#!/bin/bash
. "$(dirname "$0")/lib.sh"
bin="${DIFF_PANEL_BIN:-$bin}"
out="${1:-$root/target/diff-panel}"
only="${2:-}"
fixture=$(mktemp -d "${TMPDIR:-/tmp}/dfx.XXXXXX")
trap 'cleanup; chmod -R u+rwX "$fixture" 2>/dev/null; rm -rf "$fixture"' EXIT
state="$MUXY_DIR/desktop-state.json"

launch() {
  "$bin/muxy-app" >>"$MUXY_DIR/app.log" 2>&1 &
  app_pid=$!
  window=
  for _ in $(seq 40); do
    window=$("$root/target/check/winid" "$app_pid") && break
    sleep 0.25
  done
  [ -n "$window" ] || { tail -20 "$MUXY_DIR/app.log"; die "no app window"; }
}

quit() {
  kill "$app_pid" 2>/dev/null && wait "$app_pid" 2>/dev/null
  app_pid=
}

edit() {
  python3 -I - "$state" "$@" <<'PY' || die "could not edit $state"
import json, sys
path, project, settings = sys.argv[1], sys.argv[2], json.loads(sys.argv[3])
with open(path) as file:
    data = json.load(file)
target = next(p for p in data["projects"] if p["name"] == project and p["tabs"])
data["window"]["current_project"] = target["id"]
data["window"]["bounds"] = {"x": 80.0, "y": 60.0, "width": settings.pop("width", 1500.0), "height": 900.0}
tab = target["tabs"][0]
data["window"]["active_pane"] = tab["panes"][0]["id"]
data["window"]["selected_tab"][target["id"]] = tab["id"]
tab["diff_panel"] = True
tab["diff_panel_ratio"] = settings.pop("ratio", 0.35)
tab["diff"] = settings
with open(path, "w") as file:
    json.dump(data, file)
PY
}

shoot() {
  local name=$1 project=$2 settings=$3 wait=${4:-3}
  case " $only " in "  ") ;; *" $name "*) ;; *) return ;; esac
  edit "$project" "$settings"
  launch
  sleep "$wait"
  screencapture -x -o -l "$window" "$out/$name.png" || die "screencapture of $name failed"
  quit
  echo "$out/$name.png"
}

theme() {
  "$bin/muxy" config set appearance.dark_theme "$1" >/dev/null || die "theme $1 not accepted"
  "$bin/muxy" config set appearance.light_theme "$1" >/dev/null || die "theme $1 not accepted"
}

rm -rf "$out" && mkdir -p "$out"
"$root/scripts/check/build.sh" || die "swift helpers did not build"
"$root/scripts/check/diff-fixture.sh" "$fixture/r" >/dev/null || die "fixture failed"
"$bin/muxy" config set appearance.onboarding_completed true >/dev/null || die "config set failed"
theme "Dark Modern"
launch
for project in feature clean plain many orphan locked; do
  id=$("$bin/muxy" project add "$fixture/r/$project" --name "$project" | awk 'NR == 1 {print $1}')
  [ -n "$id" ] || die "project add $project failed"
  session=$("$bin/muxy" session create "$id") || die "session create $project failed"
  "$bin/muxy" session show "$session" >/dev/null || die "session show $project failed"
done
for _ in $(seq 40); do
  python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); sys.exit(0 if all(p["tabs"] for p in d["projects"] if not p["home"]) else 1)' "$state" 2>/dev/null && break
  sleep 0.25
done
quit

shoot side-by-side-rust feature '{"file":"src/lib.rs"}'
shoot inline-rust feature '{"inline":true,"file":"src/lib.rs"}'
shoot files-list feature '{"file":"src/utils/strings.rs"}'
shoot files-tree feature '{"file":"src/utils/strings.rs","tree":true}'
shoot files-collapsed feature '{"file":"src/lib.rs","files_closed":true}'
shoot files-resized feature '{"file":"web/app.ts","files_ratio":0.6}'
shoot collapsed-ts feature '{"file":"web/app.ts"}'
shoot expanded-ts feature '{"file":"web/app.ts","expanded":true}'
shoot change-3-of-n feature '{"file":"src/lib.rs","change":2}'
shoot ruler-expanded-ts feature '{"file":"web/app.ts","expanded":true,"change":2}'
shoot selection feature '{"file":"src/lib.rs","selection":{"anchor":[10,8],"head":[13,12]}}'
shoot moves-bottom feature '{"file":"src/lib.rs","change":5}'
shoot moves-hidden feature '{"file":"src/lib.rs","hide_moves":true}'
shoot find-open feature '{"file":"src/lib.rs","find":"retries","find_match":1}'
shoot find-on-changed-word feature '{"file":"src/lib.rs","find":"attempts","find_match":0}'
shoot find-regex-whole-word feature '{"file":"src/lib.rs","find":"retr\\w+","find_regex":true,"find_word":true}'
shoot current-change feature '{"file":"web/app.ts","change":1}'
shoot whitespace-ignored-py feature '{"file":"tools/format.py"}'
shoot whitespace-shown-py feature '{"file":"tools/format.py","whitespace":true}'
shoot added feature '{"file":"src/added.rs"}'
shoot deleted feature '{"file":"src/old_module.rs"}'
shoot renamed feature '{"file":"src/utils/strings.rs"}'
shoot untracked feature '{"file":"notes/todo.txt"}'
shoot binary-sizes feature '{"file":"assets/data.bin"}'
shoot image-changed feature '{"file":"assets/logo.png"}'
shoot image-added feature '{"file":"assets/icon.png"}'
shoot image-actual-size feature '{"file":"assets/logo.png","image_actual":true}'
shoot image-zoomed feature '{"file":"assets/icon.png","image_actual":true}'
shoot renamed-unchanged feature '{"file":"docs/handbook.md"}'
shoot long-lines feature '{"file":"web/long.js"}'
shoot wrap-long-lines feature '{"file":"web/long.js","wrap":true}'
shoot json feature '{"file":"config.json"}'
shoot markdown feature '{"file":"README.md"}'
shoot narrow feature '{"file":"src/lib.rs","ratio":0.72}'
shoot narrow-more feature '{"file":"src/utils/strings.rs","ratio":0.8}'
shoot large feature '{"file":"gen/schema.ts"}' 6
shoot many-files many '{"file":"many/part09/module_199.rs"}'
shoot empty clean '{}'
shoot not-a-repo plain '{}'
shoot no-target orphan '{}'
shoot error locked '{"file":"secret.txt"}'
shoot loading feature '{"file":"gen/schema.ts"}' 0
shoot stopped-early feature '{"file":"gen/handlers.ts"}' 5
shoot computed-exactly feature '{"file":"gen/routes.ts","find":"route599 ","find_match":0}'
shoot files-top feature '{"file":"config.json","tree":true}'
shoot files-selected-last feature '{"file":"web/long.js"}'
shoot find-current-match feature '{"file":"src/lib.rs","find":"retries","find_match":0}'
shoot moved-label feature '{"file":"src/lib.rs","inline":true,"change":5}'
shoot narrow-header feature '{"file":"src/lib.rs","ratio":0.85}'
shoot end-of-file feature '{"file":"src/lib.rs","change":7}'
shoot guides feature '{"file":"tools/format.py","expanded":true}'
shoot find-match-offscreen feature '{"file":"web/long.js","find":"changed-2-17"}'
shoot find-no-results feature '{"file":"src/lib.rs","find":"retried"}'
shoot find-narrow feature '{"file":"src/lib.rs","find":"retries","find_match":1,"ratio":0.72}'
shoot narrowest feature '{"file":"src/lib.rs","ratio":0.85,"width":1150.0}'
shoot current-change-filler feature '{"file":"src/lib.rs","change":5}'
shoot loading-bar feature '{"file":"gen/routes.ts"}' 0
shoot selection-multiline feature '{"file":"src/lib.rs","selection":{"anchor":[12,4],"head":[16,10]}}'
shoot hidden-bar-centered feature '{"file":"web/app.ts","files_closed":true}'
theme "Atom One Light"
shoot light-side-by-side-rust feature '{"file":"src/lib.rs"}'
shoot light-inline-rust feature '{"inline":true,"file":"src/lib.rs"}'
shoot light-moves-bottom feature '{"file":"src/lib.rs","change":5}'
shoot light-find-current-match feature '{"file":"src/lib.rs","find":"retries","find_match":0}'
shoot light-find-open feature '{"file":"src/lib.rs","find":"retries","find_match":1}'
shoot light-files-selected feature '{"file":"src/utils/strings.rs"}'
shoot light-selection feature '{"file":"src/lib.rs","selection":{"anchor":[10,8],"head":[13,12]}}'
shoot light-image-changed feature '{"file":"assets/logo.png"}'
shoot light-narrow-more feature '{"file":"src/utils/strings.rs","ratio":0.8}'
