#!/bin/bash
# Usage: scripts/check/diff-perf.sh
# Opens the 20,000-row gen/schema.ts diff of the fixture in the release app and prints p50/p95/p99
# frame time while it scrolls 600 frames, time from launch to the first painted rows and to the
# highlighted rows, and terminal echo round-trip with the panel closed and open while a file in the
# worktree changes every 100 ms. FAIL when the scroll p95 exceeds 8.3 ms.
# MUXY_DIFF_PERF=1 (with MUXY_DIR set) makes the app print "diff-perf <stage> <epoch ms>" to stderr
# and scroll the shown diff by itself once it is highlighted; without it the app does neither.
# Frame times are gpui's own "frame duration" lines (ZED_MEASUREMENTS=1): the time to draw and
# present one frame, not the interval between frames.
. "$(dirname "$0")/diff-lib.sh"
log="$MUXY_DIR/app.log"

echo_round_trips() {
  python3 -I - "$bin/muxy" "$session" <<'PY'
import statistics, subprocess, sys, time
muxy, session = sys.argv[1], sys.argv[2]
times = []
for n in range(30):
    token = f"zq{n}x{time.time_ns() % 100000}"
    start = time.perf_counter()
    subprocess.run([muxy, "session", "send", session, token], check=True, capture_output=True)
    subprocess.run([muxy, "session", "wait", session, "--text", token, "--timeout-ms", "5000"], check=True, capture_output=True)
    times.append((time.perf_counter() - start) * 1000)
    subprocess.run([muxy, "session", "send-keys", session, "Ctrl+C"], check=True, capture_output=True)
    time.sleep(0.1)
times.sort()
print(f"p50 {statistics.median(times):.1f} ms, p95 {times[int(len(times) * 0.95) - 1]:.1f} ms over {len(times)}")
PY
}

setup feature
edit feature '{"file":"gen/schema.ts","files_closed":true}'
: >"$log"
started=$(python3 -I -c 'import time; print(time.time_ns() // 1000000)')
export MUXY_DIFF_PERF=1 ZED_MEASUREMENTS=1
launch
unset MUXY_DIFF_PERF ZED_MEASUREMENTS
for _ in $(seq 240); do
  grep -q "diff-perf scrolled" "$log" && break
  sleep 0.25
done
grep -q "diff-perf scrolled" "$log" || die "the diff did not finish scrolling in 60 s"
python3 -I - "$log" "$started" <<'PY' || scroll=FAIL
import re, sys
lines = open(sys.argv[1], errors="replace").read().splitlines()
started = int(sys.argv[2])
marks = {}
frames = []
units = {"s": 1000.0, "ms": 1.0, "µs": 0.001, "ns": 0.000001}
for line in lines:
    mark = re.match(r"diff-perf (\w+) (\d+)", line)
    if mark:
        marks[mark[1]] = int(mark[2])
        continue
    frame = re.match(r"frame duration: ([\d.]+)(s|ms|µs|ns)$", line)
    if frame and "scrolling" in marks and "scrolled" not in marks:
        frames.append(float(frame[1]) * units[frame[2]])
frames.sort()
pick = lambda share: frames[min(len(frames) - 1, int(len(frames) * share))]
p95 = pick(0.95)
print(f"scroll frames: {len(frames)}, p50 {pick(0.5):.2f} ms, p95 {p95:.2f} ms, p99 {pick(0.99):.2f} ms")
print(f"launch to first painted rows: {marks['painted'] - started} ms")
print(f"launch to highlighted rows: {marks['highlighted'] - started} ms")
sys.exit(0 if frames and p95 <= 8.3 else 1)
PY
quit

edit feature '{"file":"gen/schema.ts","files_closed":true,"open":false}'
launch
sleep 3
closed=$(echo_round_trips) || die "echo with the panel closed failed"
echo "echo round trip, panel closed: $closed"
quit

edit feature '{"file":"gen/schema.ts","files_closed":true}'
launch
sleep 3
( while :; do echo "$RANDOM$RANDOM" >"$fixture/r/feature/notes/touched.txt"; sleep 0.1; done ) &
toucher=$!
open=$(echo_round_trips)
status=$?
kill "$toucher" 2>/dev/null; wait "$toucher" 2>/dev/null
[ $status -eq 0 ] || die "echo with the panel open failed"
echo "echo round trip, panel open and refreshing: $open"
quit
[ "${scroll:-PASS}" = PASS ] && verdict PASS "scroll p95 within 8.3 ms" || verdict FAIL "scroll p95 over 8.3 ms"
