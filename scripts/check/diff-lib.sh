. "$(dirname "$0")/lib.sh"
bin="${DIFF_PANEL_BIN:-$bin}"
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
tab["diff_panel"] = settings.pop("open", True)
tab["diff_panel_ratio"] = settings.pop("ratio", 0.35)
tab["diff"] = settings
with open(path, "w") as file:
    json.dump(data, file)
PY
}

setup() {
  "$root/scripts/check/build.sh" || die "swift helpers did not build"
  "$root/scripts/check/diff-fixture.sh" "$fixture/r" >/dev/null || die "fixture failed"
  "$bin/muxy" config set appearance.onboarding_completed true >/dev/null || die "config set failed"
  launch
  for project in "$@"; do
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
}
