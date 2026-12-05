import AppKit
import CoreMedia
import ScreenCaptureKit

struct Options {
    var pid: pid_t?
    var bundle: String?
    var windowID: CGWindowID?
    var count = 100
    var label = ""
    var keyCode: CGKeyCode = 7
    var timeoutMs = 500.0
}

func parseOptions() -> Options {
    var o = Options()
    var args = CommandLine.arguments.dropFirst().makeIterator()
    while let a = args.next() {
        if a == "--list" { listWindows(); exit(0) }
        let v = args.next() ?? ""
        switch a {
        case "--pid": o.pid = pid_t(v)
        case "--bundle": o.bundle = v
        case "--window": o.windowID = CGWindowID(v)
        case "-n": o.count = Int(v) ?? 100
        case "--label": o.label = v
        default:
            FileHandle.standardError.write("usage: measure --list | (--window ID | --pid PID | --bundle ID) [-n 100] [--label name]\n".data(using: .utf8)!)
            exit(2)
        }
    }
    return o
}

func listWindows() {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    for w in list where (w[kCGWindowLayer as String] as? Int) == 0 && ((w[kCGWindowAlpha as String] as? Double) ?? 1) > 0 && !isCaptureIndicator(w) {
        print("\(w[kCGWindowNumber as String]!)\t\(w[kCGWindowOwnerPID as String]!)\t\(w[kCGWindowOwnerName as String] ?? "")\t\(w[kCGWindowName as String] ?? "")")
    }
}

func die(_ s: String) -> Never {
    FileHandle.standardError.write((s + "\n").data(using: .utf8)!)
    exit(1)
}

func isCaptureIndicator(_ w: [String: Any]) -> Bool {
    let b = w[kCGWindowBounds as String] as? [String: Double] ?? [:]
    return (b["Width"] ?? 999) < 100 && (b["Height"] ?? 999) < 40
}

func frontWindow() -> (id: CGWindowID, pid: pid_t)? {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    var app: CFTypeRef?
    var focused: pid_t = 0
    guard AXUIElementCopyAttributeValue(AXUIElementCreateSystemWide(), kAXFocusedApplicationAttribute as CFString, &app) == .success else { return nil }
    AXUIElementGetPid(app as! AXUIElement, &focused)
    for w in list where (w[kCGWindowOwnerPID as String] as? pid_t) == focused && (w[kCGWindowLayer as String] as? Int) == 0 && ((w[kCGWindowAlpha as String] as? Double) ?? 1) > 0 && !isCaptureIndicator(w) {
        return (w[kCGWindowNumber as String] as! CGWindowID, w[kCGWindowOwnerPID as String] as! pid_t)
    }
    return nil
}

func resolveWindow(_ o: Options) -> CGWindowID {
    if let id = o.windowID { return id }
    var pid = o.pid
    if pid == nil, let b = o.bundle {
        pid = NSRunningApplication.runningApplications(withBundleIdentifier: b).first?.processIdentifier
    }
    guard let pid else { die("target app not running") }
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    guard let w = list.first(where: { ($0[kCGWindowOwnerPID as String] as? pid_t) == pid && ($0[kCGWindowLayer as String] as? Int) == 0 }) else {
        die("no on-screen window for pid \(pid)")
    }
    return w[kCGWindowNumber as String] as! CGWindowID
}

@_silgen_name("_AXUIElementGetWindow")
func _AXUIElementGetWindow(_ el: AXUIElement, _ id: UnsafeMutablePointer<CGWindowID>) -> AXError

func bringToFront(pid: pid_t, window: CGWindowID) {
    let axApp = AXUIElementCreateApplication(pid)
    var ref: CFTypeRef?
    AXUIElementCopyAttributeValue(axApp, kAXWindowsAttribute as CFString, &ref)
    for w in (ref as? [AXUIElement]) ?? [] {
        var id: CGWindowID = 0
        if _AXUIElementGetWindow(w, &id) == .success, id == window {
            AXUIElementSetAttributeValue(w, kAXMainAttribute as CFString, kCFBooleanTrue)
            AXUIElementPerformAction(w, kAXRaiseAction as CFString)
        }
    }
    activate(pid: pid)
}

func activate(pid: pid_t) {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
    p.arguments = ["-e", "tell application \"System Events\" to set frontmost of (first process whose unix id is \(pid)) to true"]
    try? p.run()
    p.waitUntilExit()
}

var timebase = mach_timebase_info_data_t()
mach_timebase_info(&timebase)
func ms(_ ticks: UInt64) -> Double { Double(ticks) * Double(timebase.numer) / Double(timebase.denom) / 1e6 }

struct Rect { var x0 = 0, y0 = 0, x1 = 0, y1 = 0 }

final class Capture: NSObject, SCStreamOutput {
    let lock = NSLock()
    let signal = DispatchSemaphore(value: 0)
    var latest: CVPixelBuffer?
    var latestTime: UInt64 = 0
    var frameTimes: [UInt64] = []

    func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen,
              let atts = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let raw = atts.first?[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete,
              let t = atts.first?[.displayTime] as? UInt64,
              let pb = CMSampleBufferGetImageBuffer(sb) else { return }
        lock.lock()
        latest = pb
        latestTime = t
        frameTimes.append(t)
        lock.unlock()
        signal.signal()
    }

    func snapshot() -> (CVPixelBuffer, UInt64)? {
        lock.lock(); defer { lock.unlock() }
        guard let p = latest else { return nil }
        return (p, latestTime)
    }
}

func pixels(_ pb: CVPixelBuffer, _ r: Rect) -> [UInt8] {
    CVPixelBufferLockBaseAddress(pb, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(pb, .readOnly) }
    let base = CVPixelBufferGetBaseAddress(pb)!.assumingMemoryBound(to: UInt8.self)
    let stride = CVPixelBufferGetBytesPerRow(pb)
    var out = [UInt8]()
    out.reserveCapacity((r.x1 - r.x0) * (r.y1 - r.y0) * 4)
    for y in r.y0..<r.y1 {
        let row = base + y * stride
        out.append(contentsOf: UnsafeBufferPointer(start: row + r.x0 * 4, count: (r.x1 - r.x0) * 4))
    }
    return out
}

func changed(_ a: [UInt8], _ b: [UInt8]) -> Int {
    var n = 0
    var i = 0
    while i < a.count {
        if abs(Int(a[i]) - Int(b[i])) > 40 || abs(Int(a[i+1]) - Int(b[i+1])) > 40 || abs(Int(a[i+2]) - Int(b[i+2])) > 40 { n += 1 }
        i += 4
    }
    return n
}

func changedBox(_ a: [UInt8], _ b: [UInt8], w: Int, h: Int) -> Rect? {
    var r = Rect(x0: w, y0: h, x1: 0, y1: 0)
    for y in 0..<h { for x in 0..<w {
        let i = (y * w + x) * 4
        if abs(Int(a[i]) - Int(b[i])) > 40 || abs(Int(a[i+1]) - Int(b[i+1])) > 40 || abs(Int(a[i+2]) - Int(b[i+2])) > 40 {
            r.x0 = min(r.x0, x); r.y0 = min(r.y0, y); r.x1 = max(r.x1, x + 1); r.y1 = max(r.y1, y + 1)
        }
    } }
    return r.x1 > r.x0 ? r : nil
}

var targetWindow: CGWindowID = 0
var focusLost = false
func key(_ code: CGKeyCode) -> UInt64 {
    if focusLost { return 0 }
    if let f = frontWindow(), f.id != targetWindow {
        focusLost = true
        let info = (CGWindowListCopyWindowInfo([.optionIncludingWindow], f.id) as? [[String: Any]])?.first ?? [:]
        FileHandle.standardError.write("focus moved to window \(f.id) \(info[kCGWindowOwnerName as String] ?? "") \(info[kCGWindowBounds as String] ?? "")\n".data(using: .utf8)!)
        return 0
    }
    let src = CGEventSource(stateID: .hidSystemState)
    let down = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: true)!
    let up = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: false)!
    let t = mach_absolute_time()
    down.post(tap: .cghidEventTap)
    up.post(tap: .cghidEventTap)
    return t
}

func waitFrame(_ cap: Capture, until deadline: Date, _ pred: (CVPixelBuffer, UInt64) -> Bool) -> (CVPixelBuffer, UInt64)? {
    while Date() < deadline {
        if let s = cap.snapshot(), pred(s.0, s.1) { return s }
        _ = cap.signal.wait(timeout: .now() + .milliseconds(5))
    }
    return nil
}

func pct(_ s: [Double], _ p: Double) -> Double {
    s.isEmpty ? .nan : s[min(s.count - 1, Int((Double(s.count - 1) * p).rounded()))]
}

let opts = parseOptions()
let wid = resolveWindow(opts)
targetWindow = wid
guard let winInfo = (CGWindowListCopyWindowInfo([.optionIncludingWindow], wid) as? [[String: Any]])?.first,
      let ownerPID = winInfo[kCGWindowOwnerPID as String] as? pid_t else { die("window \(wid) not found") }
let app = NSRunningApplication(processIdentifier: ownerPID)
let appName = app?.localizedName ?? "?"

let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
guard let scw = content.windows.first(where: { $0.windowID == wid }) else { die("window \(wid) not capturable") }
let filter = SCContentFilter(desktopIndependentWindow: scw)
let cfg = SCStreamConfiguration()
let scale = CGFloat(filter.pointPixelScale)
let W = Int(filter.contentRect.width * scale), H = Int(filter.contentRect.height * scale)
cfg.width = W
cfg.height = H
cfg.minimumFrameInterval = CMTime(value: 1, timescale: 240)
cfg.queueDepth = 8
cfg.showsCursor = false
cfg.pixelFormat = kCVPixelFormatType_32BGRA
let cap = Capture()
let stream = SCStream(filter: filter, configuration: cfg, delegate: nil)
try stream.addStreamOutput(cap, type: .screen, sampleHandlerQueue: DispatchQueue(label: "cap", qos: .userInteractive))
try await stream.startCapture()

let previousApp = NSWorkspace.shared.frontmostApplication
bringToFront(pid: ownerPID, window: wid)
let activateDeadline = Date().addingTimeInterval(3)
while frontWindow()?.id != wid && Date() < activateDeadline { usleep(20_000) }
guard frontWindow()?.id == wid else { try? await stream.stopCapture(); die("abort: window \(wid) is not frontmost, front is \(String(describing: frontWindow()))") }
usleep(300_000)
_ = key(36)
usleep(300_000)

let full = Rect(x0: 0, y0: 0, x1: W, y1: H)
var region = Rect()
var baseRef = [UInt8](), typedRef = [UInt8]()
var calibrated = false
for _ in 0..<5 {
    guard let (b0, _) = cap.snapshot() else { usleep(100_000); continue }
    let before = pixels(b0, full)
    _ = key(opts.keyCode)
    usleep(250_000)
    guard let (b1, _) = cap.snapshot() else { continue }
    let after = pixels(b1, full)
    _ = key(51)
    usleep(250_000)
    guard let box = changedBox(before, after, w: W, h: H) else { continue }
    let cellH = box.y1 - box.y0
    if box.x1 - box.x0 > cellH * 2 || cellH > H / 10 { continue }
    region = Rect(x0: max(0, box.x0 - 4), y0: max(0, box.y0 - 4), x1: min(W, box.x1 + 4), y1: min(H, box.y1 + 4))
    baseRef = pixels(b0, region)
    typedRef = pixels(b1, region)
    calibrated = true
    break
}
guard !focusLost else { try? await stream.stopCapture(); die("abort: focus left window \(wid) during calibration") }
guard calibrated else { try? await stream.stopCapture(); die("calibration failed: no single-cell change seen after typing") }
let typedDiff = changed(baseRef, typedRef)

var lat = [Double](), errors = 0, notChar = 0, aborted = false
for _ in 0..<opts.count {
    if focusLost { aborted = true; break }
    let settled = waitFrame(cap, until: Date().addingTimeInterval(0.5)) { pb, _ in changed(pixels(pb, region), baseRef) < typedDiff / 5 }
    if settled == nil { errors += 1; _ = key(51); usleep(200_000); continue }
    usleep(useconds_t.random(in: 30_000...90_000))
    let t0 = key(opts.keyCode)
    if focusLost { aborted = true; break }
    let hit = waitFrame(cap, until: Date().addingTimeInterval(opts.timeoutMs / 1000)) { pb, t in
        t > t0 && changed(pixels(pb, region), baseRef) >= typedDiff / 2
    }
    if let (pb, t) = hit {
        if changed(pixels(pb, region), typedRef) < typedDiff / 5 { lat.append(ms(t - t0)) } else { notChar += 1; errors += 1 }
    } else { errors += 1 }
    usleep(40_000)
    _ = key(51)
}
try? await stream.stopCapture()
aborted = aborted || focusLost
if !aborted, let previousApp, previousApp.processIdentifier != ownerPID { activate(pid: previousApp.processIdentifier) }

let frameDeltas = zip(cap.frameTimes.dropFirst(), cap.frameTimes).map { ms($0 - $1) }.filter { $0 > 0.5 }
let minFrame = frameDeltas.min() ?? .nan
let s = lat.sorted()
var loads = [Double](repeating: 0, count: 3)
getloadavg(&loads, 3)
let load = loads[0]
let summary: [String: Any] = [
    "label": opts.label.isEmpty ? appName : opts.label,
    "app": appName,
    "version": app?.bundleURL.flatMap { Bundle(url: $0)?.infoDictionary?["CFBundleShortVersionString"] as? String } ?? "?",
    "window": wid,
    "samples": s.count,
    "errors": errors,
    "not_char": notChar,
    "aborted": aborted,
    "p50": pct(s, 0.5), "p90": pct(s, 0.9), "p99": pct(s, 0.99),
    "min": s.first ?? .nan, "max": s.last ?? .nan,
    "min_frame_interval_ms": minFrame,
    "load1": load,
    "cell_px": [region.x1 - region.x0, region.y1 - region.y0],
    "ts": ISO8601DateFormatter().string(from: Date()),
]
func f(_ x: Any?) -> String { String(format: "%.1f", (x as? Double) ?? .nan) }
print("\(summary["label"]!): p50 \(f(summary["p50"])) ms  p90 \(f(summary["p90"]))  p99 \(f(summary["p99"]))  min \(f(summary["min"]))  max \(f(summary["max"]))  n=\(s.count)  errors=\(errors)\(aborted ? "  ABORTED (focus lost)" : "")")
let clean = summary.mapValues { v -> Any in (v as? Double).map { $0.isFinite ? (($0 * 100).rounded() / 100.0) as Any : NSNull() as Any } ?? v }
print(String(data: try JSONSerialization.data(withJSONObject: clean, options: [.sortedKeys]), encoding: .utf8)!)
exit(aborted ? 3 : 0)
