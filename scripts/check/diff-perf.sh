#!/bin/bash
# Usage: scripts/check/diff-perf.sh
# Opens the 20,000-row gen/schema.ts diff of the fixture in the release app and prints p50/p95/p99
# frame time while it scrolls 600 frames, time from launch to the first painted rows and to the
# highlighted rows, and terminal echo round-trip with the panel closed and open while a file in the
# worktree changes every 100 ms. FAIL when the scroll p95 exceeds 8.3 ms.
# MUXY_DIFF_PERF=1 (with MUXY_DIR set) makes the app print "diff-perf <stage> <epoch µs>" to stderr
# and scroll the shown diff by itself once it is highlighted; without it the app does neither.
# Frame times are gpui's own "frame duration" lines (ZED_MEASUREMENTS=1): the time to draw and
# present one frame. Frame intervals are the time between the app's own per-frame scroll steps, so a
# dropped frame shows as an interval of two or more refreshes.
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
steps = []
units = {"s": 1000.0, "ms": 1.0, "µs": 0.001, "ns": 0.000001}
for line in lines:
    mark = re.match(r"diff-perf (\w+) (\d+)", line)
    if mark:
        marks[mark[1]] = int(mark[2]) / 1000
        if mark[1] == "frame":
            steps.append(marks["frame"])
        continue
    frame = re.match(r"frame duration: ([\d.]+)(s|ms|µs|ns)$", line)
    if frame and "scrolling" in marks and "scrolled" not in marks:
        frames.append(float(frame[1]) * units[frame[2]])
pick = lambda values, share: values[min(len(values) - 1, int(len(values) * share))]
frames.sort()
p95 = pick(frames, 0.95)
print(f"scroll frames: {len(frames)}, p50 {pick(frames, 0.5):.2f} ms, p95 {p95:.2f} ms, p99 {pick(frames, 0.99):.2f} ms")
gaps = sorted(later - earlier for earlier, later in zip(steps, steps[1:]))
refresh = pick(gaps, 0.5)
late = sum(gap > refresh * 1.5 for gap in gaps)
print(f"frame intervals: {len(gaps)}, p50 {refresh:.2f} ms, p95 {pick(gaps, 0.95):.2f} ms, max {gaps[-1]:.2f} ms, {late} over 1.5 x p50")
print(f"launch to first painted rows: {marks['painted'] - started:.0f} ms")
print(f"launch to highlighted rows: {marks['highlighted'] - started:.0f} ms")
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
[ "${scroll:-PASS}" = PASS ] && { echo "PASS: scroll p95 within 8.3 ms"; exit 0; }
echo "FAIL: scroll p95 over 8.3 ms"
exit 1
