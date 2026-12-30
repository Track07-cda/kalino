import Foundation

/// A stand-in desktop for tests and for `kalino-agent --fake`: a 640 by 400 screen that answers actions the way an
/// app would, a little later and in two redraws (a click draws a square where it landed, typing a line of text
/// echoed at once, a key a mark in the corner), two windows, and a microphone playing a tone. It lets the host's side
/// (crates/desktop/src/agent.rs) be tested against the real agent without a Mac. It is one display, its screen; a
/// test may give it more (screens), each shown as a plain grey picture of its own, and move its windows onto one
/// (shift).
public final class FakeDesktop: Desktop {
    public let redraws: Redraws? = Redraws()
    public let width = 640, height = 400
    public var delay = 0.03                       // how long an app takes to redraw after an action
    public var listing = 0.0                      // how long its controls take to read (an app slow to answer)
    public private(set) var lists = 0             // how many readings of its controls began
    private let lock = NSLock()
    private var pixels: [UInt8]
    private var focused = 1
    private let named = Refs<Int>(hash: { $0 }, same: { $0 == $1 })     // the stand-in controls' refs
    private var caret = 0
    public private(set) var performed: [Action] = []
    public private(set) var shown: [[String: Any]] = []
    public private(set) var island: (x: Double, y: Double)?     // where move_island put its top middle
    /// Its displays, the first its screen.
    public var screens = [FakeDesktop.screen]
    /// How far its windows are from where they start.
    public var shift = (x: 0, y: 0)
    public var pointerAt: CGPoint?

    /// The stand-in's one display: its screen, at the desktop's top left.
    public static let screen = Display(id: "1", x: 0, y: 0, w: 640, h: 400, main: true)

    public init() {
        pixels = [UInt8](repeating: 40, count: 640 * 400 * 4)
    }

    public func displays() -> [Display] {
        lock.withLock { screens }
    }

    public func moveIsland(to top: (x: Double, y: Double)) -> Bool {
        lock.withLock { island = top }
        return true
    }

    /// The focused window's box (its windows have no agent's own among them).
    public func front() -> CGRect? {
        windows().first.map { w in
            CGRect(x: w["x"] as? Int ?? 0, y: w["y"] as? Int ?? 0, width: w["w"] as? Int ?? 0,
                   height: w["h"] as? Int ?? 0)
        }
    }

    public func pointer() -> CGPoint? {
        lock.withLock { pointerAt }
    }

    /// Its screen now, as a test takes it.
    public func grab() throws -> Frame {
        try grab(FakeDesktop.screen)
    }

    public func grab(_ on: Display) throws -> Frame {
        lock.lock()
        defer { lock.unlock() }
        if on.id != screens.first?.id {
            let w = Int(on.w / on.unit * on.scale), h = Int(on.h / on.unit * on.scale)
            return Frame(width: w, height: h, pixels: [UInt8](repeating: 90, count: w * h * 4))
        }
        return Frame(width: width, height: height, pixels: pixels)
    }

    /// A box of one grey drawn by "the app": now, or after `delay` and again a moment later, or `echoed` (typed text)
    /// now and again `delay` later; each a redraw.
    func draw(x: Int, y: Int, w: Int, h: Int, grey: UInt8, later: Bool = true, echoed: Bool = false) {
        let paint = { [self] in
            lock.lock()
            for row in 0..<height where y..<y + h ~= row {
                for col in 0..<width where x..<x + w ~= col {
                    let i = (row * width + col) * 4
                    pixels[i] = grey
                    pixels[i + 1] = grey
                    pixels[i + 2] = grey
                    pixels[i + 3] = 255
                }
            }
            lock.unlock()
            redraws?.note(box: Region(x, y, x + w, y + h))
        }
        if !later || echoed {
            paint()                              // at once: a thread let run late would miss the look
        }
        guard later else {
            return
        }
        let (wait, times) = (delay, echoed ? 1 : 2)
        let app = Thread {                       // not a dispatch queue, whose work can start seconds late
            for _ in 0..<times {
                Thread.sleep(forTimeInterval: wait)
                paint()
            }
        }
        app.qualityOfService = .userInteractive
        app.start()
    }

    public var during: ((Action) -> Void)?        // what happens meanwhile, as each action runs (tests)

    public func perform(_ a: Action) throws {
        if !a.target.isEmpty, ["click", "type"].contains(a.kind), named.node(a.target) == nil {
            throw Controls.stale(a.target)       // a ref no reading knows: nothing is done
        }
        lock.lock()
        performed.append(a)
        lock.unlock()
        during?(a)
        switch a.kind {
        case "click":
            guard let x = a.int("x"), let y = a.int("y") else {
                return
            }
            draw(x: x - 24, y: y - 24, w: 48, h: 48, grey: 250)
        case "type":
            let n = (a.string("text") ?? "").count
            draw(x: 20 + caret * 8, y: 300, w: n * 8, h: 16, grey: 200, echoed: true)
            caret += n
        case "keys":
            if Keys.combo(a.string("combo") ?? "").keys != ["escape"] {
                draw(x: width - 48, y: 0, w: 48, h: 48, grey: 120)
            }
        case "scroll":
            draw(x: 100, y: 100, w: 200, h: 100, grey: 90)
        case "activate_app":
            let app = a.string("app") ?? ""
            guard let i = ["Finder", "Preview"].firstIndex(of: app) else {
                throw AgentError.unable("no app named \(app)")
            }
            lock.lock()
            focused = i + 1
            lock.unlock()
            draw(x: 0, y: 0, w: width, h: 20, grey: 60 + UInt8(i) * 40)
        case "press", "select", "set_value":
            guard named.node(a.target) != nil else {
                throw Controls.stale(a.target)
            }
            draw(x: 300, y: 200, w: 40, h: 40, grey: 180)
        default:
            break                                // move, drag, mouse and key down or up: nothing to see
        }
    }

    public func composed(_ frame: Frame, on: Display, width: Int) throws -> Frame {
        let logical = max(Int(on.size.width), 1)
        return shrunk(frame, width: width > 0 && width < logical ? width : logical)
    }

    public func encode(_ picture: Frame, as format: PictureFormat) throws -> [UInt8] {
        png(picture)                             // every format as PNG: the host reads what it gets
    }

    public func windows() -> [[String: Any]] {
        lock.lock()
        let (f, dx, dy) = (focused, shift.x, shift.y)
        lock.unlock()
        let all: [[String: Any]] = [
            ["id": "0x00000001", "app": "Finder", "title": "Downloads", "x": 20 + dx, "y": 40 + dy, "w": 400, "h": 300,
             "pid": 101],
            ["id": "0x00000002", "app": "Preview", "title": "a.pdf", "x": 200 + dx, "y": 60 + dy, "w": 400, "h": 300,
             "pid": 102],
        ]
        let id = String(format: "0x%08x", f)
        return all.filter { $0["id"] as? String == id } + all.filter { $0["id"] as? String != id }
    }

    public func focus() -> (window: String, app: String) {
        lock.lock()
        defer { lock.unlock() }
        return (String(format: "0x%08x", focused), focused == 1 ? "Finder" : "Preview")
    }

    /// The stand-in window's controls, as a Mac's tree holds them.
    static let standing: [[String: Any]] = [["role": "AXButton", "label": "Open", "value": "", "selected": false,
                                              "frame": ["x": 300, "y": 200, "w": 40, "h": 20]]]

    /// Read as a Mac reads them (Controls.read), from the stand-in tree near reads too, each named by its ref.
    public func elements(on: Display) -> [String: Any] {
        lock.withLock { lists += 1 }
        Thread.sleep(forTimeInterval: listing)
        let screen = CGRect(x: 0, y: 0, width: width, height: height)
        return Controls.answer(Controls.read(roots: [-1], screen: screen, start: monotonic()) { standIn($0) },
                               refs: named)
    }

    public func controls(x: Double, y: Double) -> [[String]] {
        FakeDesktop.standing.compactMap { e in
            guard let r = FakeDesktop.rect(e), r.x0 <= x, x < r.x1, r.y0 <= y, y < r.y1 else {
                return nil
            }
            return [e["role"] as? String ?? "", e["label"] as? String ?? ""]
        } + [["AXWindow", focus().app]]
    }

    /// Read as a Mac reads it (Nearby.read), from the stand-in tree.
    public func near(_ ask: NearAsk, on: Display) -> Nearby {
        let start = monotonic()
        let screen = CGRect(x: 0, y: 0, width: width, height: height)
        guard let area = ask.area(on: screen) else {
            return Nearby()
        }
        return Nearby.read(from: [-1], in: area, screen: screen, limit: ask.limit, budget: ask.budget, start: start) {
            standIn($0)
        }
    }

    /// The stand-in tree, its nodes by number: the front window (-1), its title left out, holding the controls
    /// `standing` lists.
    private func standIn(_ i: Int) -> Nearby.Element<Int>? {
        let box = { (f: [String: Any]) in
            CGRect(x: f["x"] as? Int ?? 0, y: f["y"] as? Int ?? 0, width: f["w"] as? Int ?? 0,
                   height: f["h"] as? Int ?? 0)
        }
        guard i >= 0 else {
            return Nearby.Element(role: "AXWindow", frame: box(windows()[0]),
                                  children: Array(FakeDesktop.standing.indices))
        }
        let e = FakeDesktop.standing[i]
        return Nearby.Element(role: e["role"] as? String ?? "", label: e["label"] as? String ?? "",
                              value: e["value"] as? String ?? "", frame: box(e["frame"] as? [String: Any] ?? [:]))
    }

    /// A control's frame, from its {"x", "y", "w", "h"}.
    private static func rect(_ e: [String: Any]) -> (x0: Double, y0: Double, x1: Double, y1: Double)? {
        guard let f = e["frame"] as? [String: Int], let x = f["x"], let y = f["y"], let w = f["w"], let h = f["h"] else {
            return nil
        }
        return (Double(x), Double(y), Double(x + w), Double(y + h))
    }

    public func health() -> [String: Any] {
        ["fake": true, "permissions": ["screen": true, "accessibility": true, "input": true, "microphone": true],
         "missing": [String](), "mic": true]
    }

    public func show(_ what: [String: Any], on: Display) {
        lock.lock()
        shown.append(what)
        lock.unlock()
    }

    public private(set) var opened: [String] = []

    public func open(_ url: String) -> Bool {
        lock.lock()
        opened.append(url)
        lock.unlock()
        return true
    }

    /// A 440 Hz tone, 0.1 s a piece, on the wall clock.
    public var microphone: ((([UInt8]) -> Bool) throws -> Void)? {
        { FakeDesktop.tone(440, 1600, $0) }
    }

    /// A tone an octave above the microphone's, 0.02 s a piece.
    public var playing: ((([UInt8]) -> Bool) throws -> Void)? {
        { FakeDesktop.tone(880, 320, $0) }
    }

    private static func tone(_ hz: Double, _ samples: Int, _ take: ([UInt8]) -> Bool) {
        var n = 0
        let start = monotonic()
        while true {
            var piece = [UInt8]()
            piece.reserveCapacity(2 * samples)
            for _ in 0..<samples {
                let v = Int16(8000 * sin(2 * Double.pi * hz * Double(n) / 16000))
                piece.append(UInt8(truncatingIfNeeded: v))
                piece.append(UInt8(truncatingIfNeeded: v >> 8))
                n += 1
            }
            let due = start + Double(n) / 16000 - monotonic()
            if due > 0 {
                Thread.sleep(forTimeInterval: due)
            }
            if !take(piece) {
                return
            }
        }
    }
}

/// A frame shrunk by nearest pixel to `width` when that is narrower, as it is otherwise.
public func shrunk(_ f: Frame, width: Int) -> Frame {
    guard 0 < width && width < f.width else {
        return f
    }
    let h = max(1, Int((Double(f.height) * Double(width) / Double(f.width)).rounded()))
    var px = [UInt8](repeating: 0, count: width * h * 4)
    for y in 0..<h {
        let sy = y * f.height / h
        for x in 0..<width {
            let i = sy * f.bytesPerRow + (x * f.width / width) * 4, o = (y * width + x) * 4
            px[o..<(o + 4)] = f.pixels[i..<(i + 4)]
        }
    }
    return Frame(width: width, height: h, pixels: px)
}

/// A frame as a PNG: RGB, rows unfiltered, deflate's stored blocks. Shrunk by nearest pixel to `width` when that
/// is narrower. Plain and quick enough for tests, where the Mac writes its pictures with ImageIO.
public func png(_ f: Frame, width: Int = 0) -> [UInt8] {
    let f = shrunk(f, width: width)
    let (w, h) = (f.width, f.height)
    var raw = [UInt8]()
    raw.reserveCapacity((w * 3 + 1) * h)
    for y in 0..<h {
        raw.append(0)
        for x in 0..<w {
            let i = y * f.bytesPerRow + x * 4
            raw.append(f.pixels[i + 2])
            raw.append(f.pixels[i + 1])
            raw.append(f.pixels[i])
        }
    }
    var z: [UInt8] = [0x78, 0x01]
    var at = 0
    repeat {
        let n = min(65535, raw.count - at)
        let last: UInt8 = at + n == raw.count ? 1 : 0
        z += [last, UInt8(n & 0xFF), UInt8(n >> 8), UInt8(~n & 0xFF), UInt8((~n >> 8) & 0xFF)]
        z += raw[at..<(at + n)]
        at += n
    } while at < raw.count
    z += bigEndian(adler32(raw))
    var out: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]
    out += chunk("IHDR", bigEndian(UInt32(w)) + bigEndian(UInt32(h)) + [8, 2, 0, 0, 0])
    out += chunk("IDAT", z)
    out += chunk("IEND", [])
    return out
}

private func chunk(_ kind: String, _ data: [UInt8]) -> [UInt8] {
    let body = Array(kind.utf8) + data
    return bigEndian(UInt32(data.count)) + body + bigEndian(crc32(body))
}

private func bigEndian(_ v: UInt32) -> [UInt8] {
    [UInt8(v >> 24), UInt8((v >> 16) & 0xFF), UInt8((v >> 8) & 0xFF), UInt8(v & 0xFF)]
}

private func adler32(_ bytes: [UInt8]) -> UInt32 {
    var a: UInt32 = 1, b: UInt32 = 0
    for x in bytes {
        a = (a + UInt32(x)) % 65521
        b = (b + a) % 65521
    }
    return (b << 16) | a
}
