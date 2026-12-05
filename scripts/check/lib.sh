set -u
root=$(cd "$(dirname "$0")/../.." && pwd)
bin="$root/target/release"
check="$root/scripts/check/check.py"
name=$(basename "$0" .sh)
out="${CHECK_OUT:-$root/target/check/$name}"
export MUXY_DIR=$(cd "$(mktemp -d "${TMPDIR:-/tmp}/muxy-check.XXXXXX")" && pwd -P)
app_pid=

cleanup() {
  [ -n "$app_pid" ] && kill "$app_pid" 2>/dev/null && wait "$app_pid"
  "$bin/muxy" server stop --force >/dev/null 2>&1
  pkill -f "$MUXY_DIR/" 2>/dev/null
  for _ in $(seq 20); do pgrep -f "$MUXY_DIR/" >/dev/null || break; sleep 0.1; done
  rm -rf "$MUXY_DIR"
}
trap cleanup EXIT
trap 'exit 2' INT TERM

verdict() {
  echo "$1: $2 ($out)"
  [ "$1" = PASS ] && exit 0 || exit 1
}

die() {
  echo "ERROR: $1"
  exit 2
}

start() {
  rm -rf "$out" && mkdir -p "$out"
  "$root/scripts/check/build.sh" || die "swift helpers did not build"
  "$bin/muxy" config set appearance.onboarding_completed true >/dev/null || die "config set failed"
  [ -z "$1" ] || "$bin/muxy" config set terminal.font_families "$1" >/dev/null || die "font $1 not accepted"
  "$bin/muxy-app" >"$MUXY_DIR/app.log" 2>&1 &
  app_pid=$!
  for _ in $(seq 40); do
    window=$("$root/target/check/winid" "$app_pid") && break
    sleep 0.25
  done
  [ -n "${window:-}" ] || die "no app window"
  session=$("$bin/muxy" session create Home) || die "session create failed"
  "$bin/muxy" session show "$session" >/dev/null || die "session show failed"
}

run() {
  "$bin/muxy" session send "$session" "$1" >/dev/null && "$bin/muxy" session send-keys "$session" Enter >/dev/null
}

capture() {
  for _ in $(seq 10); do
    sleep 0.5
    screencapture -x -o -l "$window" "$out/window.png" || die "screencapture failed"
    sips -m "/System/Library/ColorSync/Profiles/sRGB Profile.icc" -s format bmp "$out/window.png" --out "$MUXY_DIR/window.bmp" >/dev/null
    reason=$(python3 -I "$check" judge "$1" "$MUXY_DIR/window.bmp" "$out")
    status=$?
    [ $status -eq 0 ] && return 0
  done
  [ $status -eq 2 ] && die "$reason after 5 s"
  return $status
}
