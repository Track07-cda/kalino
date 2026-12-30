import Foundation

/// What the agent needs from a desktop: the Mac's (KalinoMac) or a stand-in (FakeDesktop). Its points and boxes are the
/// desktop's own, global points from the main display's top left; the agent maps those of its API through the display
/// in use (Display.swift).
public protocol Desktop: AnyObject {
    /// The screen's redraws; nil when the desktop cannot report them (then settling looks every Timing.poll).
    var redraws: Redraws? { get }
    /// The displays as they are now; one at least where there is a screen to show.
    func displays() -> [Display]
    /// The front window's box, never one of the agent's own; nil for none.
    func front() -> CGRect?
    /// Where the pointer is; nil when the desktop cannot tell.
    func pointer() -> CGPoint?
    /// A display now, without the pointer.
    func grab(_ on: Display) throws -> Frame
    /// Run one action. Never a seq, a wait or a switch of display: the agent runs those itself.
    func perform(_ action: Action) throws
    /// A frame of a display as the host sees it: the pointer drawn in where it is, shrunk to `width` pixels wide when
    /// that is narrower than the frame.
    func composed(_ frame: Frame, on: Display, width: Int) throws -> Frame
    /// A picture written as JPEG, PNG or lossless WebP; as PNG when the desktop cannot write WebP.
    func encode(_ picture: Frame, as format: PictureFormat) throws -> [UInt8]
    /// The windows front to back: [{"id", "app", "title", "x", "y", "w", "h", "pid"}], in points.
    func windows() -> [[String: Any]]
    /// The focused window's id ("" when no window has the focus) and the frontmost app's name.
    func focus() -> (window: String, app: String)
    /// The front window's controls on the display `on`, as the model is shown them beside each screenshot
    /// (Controls.answer): {"elements": [{"ref", "role", "label", "value", "selected", "frame"}], "elements_partial":
    /// true when cut short}.
    func elements(on: Display) -> [String: Any]
    /// The controls at a point of the screen (in points), the deepest first, up to their window: [[role, name]];
    /// none when the desktop cannot read them.
    func controls(x: Double, y: Double) -> [[String]]
    /// What says something (a title, a description, a value) within the asked reach of a point, on the display `on`:
    /// [{"role", "label", "value", "frame": {"x", "y", "w", "h"}}], in points, and whether the asked budget or the
    /// element limit stopped the reading before its end; a reach holding the whole display reads the front app's open
    /// menus and popovers, then its focused window whole. None when the desktop cannot read it.
    func near(_ ask: NearAsk, on: Display) -> Nearby
    /// What the desktop can and may do, for /health: permissions, whether redraws are reported.
    func health() -> [String: Any]
    /// The overlay, on the display in use (`on`): {"status", "label", "ring": [x, y], "box": [x, y, w, h]} in global
    /// points, or {} to clear it.
    func show(_ what: [String: Any], on: Display)
    /// The microphone as 16 kHz mono 16-bit little-endian samples, handed over in about 0.1 s pieces until
    /// `take` answers false; nil when there is none.
    var microphone: ((_ take: ([UInt8]) -> Bool) throws -> Void)? { get }
    /// What the computer plays, all of it together before it reaches the speakers, in samples like the microphone's
    /// but pieces of about 0.02 s (Duplex.cushion covers one that comes late); silence while nothing plays. It ends
    /// when `take` answers false, or when it cannot go on: then it is started again. nil when it cannot be recorded.
    var playing: ((_ take: ([UInt8]) -> Bool) throws -> Void)? { get }
    /// Open a web page in the user's browser (a sign-in); whether it went.
    func open(_ url: String) -> Bool
    /// Kalino's own island with its top middle at `top` (desktop points); whether there is one to move.
    func moveIsland(to top: (x: Double, y: Double)) throws -> Bool
}

public extension Desktop {
    func moveIsland(to top: (x: Double, y: Double)) throws -> Bool {
        false
    }
}

/// Whether the microphone reaches the host: while the user has asked to be heard for now (the talk shortcut, the menu
/// or the window's microphone, on a Mac) or all the time ("always"). Otherwise /mic carries silence: the stream stays
/// open and no words reach the core, so talk not meant for it (someone else in the room) goes nowhere. What the window
/// and the menu show as listening is whether it hears (protocol/schema.json, host.listening): true whenever all the
/// time is; and listen(false) hears nothing at all, all the time included, until the user turns hearing on again,
/// which hears all the time again where the setting has it.
public final class Ear {
    private let lock = NSLock()
    private var on = false
    private var all: Bool
    private var kept: Bool                      // all the time as the setting has it, which listen(true) goes back to
    private var askedAt = -Double.infinity      // when the user last asked to be heard
    private let clock: () -> Double

    /// Called after either switch is set (a menu bar showing whether the user is heard), on the setter's thread.
    public var changed: (() -> Void)?

    public init(always: Bool, clock: @escaping () -> Double = { ProcessInfo.processInfo.systemUptime }) {
        all = always
        kept = always
        self.clock = clock
    }

    /// The user has asked to be heard for now: until the request ends (stop), or they stop hearing (listen).
    public var listening: Bool {
        lock.withLock { on }
    }

    /// Hear the user now, or nothing at all (protocol/schema.json, listen): on, they are heard for now, and all the
    /// time again where the setting has it; off, every hearing stops, all the time included, and the microphone gives
    /// the core only silence until the user turns hearing on again (here, or all the time).
    public func listen(_ yes: Bool) {
        lock.withLock {
            if yes && !on {
                askedAt = clock()
            }
            on = yes
            all = yes && kept
        }
        changed?()
    }

    /// Hearing for now ends (Esc, the stop of what is under way, the core once a sentence is finished), unless the user
    /// asked to be heard within the last `within` seconds: the host's stop a while after a finished sentence does not
    /// cut short the next request, begun meanwhile. All the time stays as it is.
    public func stop(unlessAskedWithin within: Double = 0) {
        let stopped = lock.withLock {
            guard on, clock() - askedAt >= within else {
                return false
            }
            on = false
            return true
        }
        if stopped {
            changed?()
        }
    }

    /// The setting: whether the user is to be heard all the time, which the microphone turned on again goes back to;
    /// whatever is heard now. A setting that comes again is checked against this, never against `always`: else the
    /// microphone turned off would be opened again.
    public var setting: Bool {
        lock.withLock { kept }
    }

    /// Heard all the time, asked or not; set (the setting), hearing for now stays as it is.
    public var always: Bool {
        get { lock.withLock { all } }
        set {
            lock.withLock {
                all = newValue
                kept = newValue
            }
            changed?()
        }
    }

    /// Whether any sound of the microphone reaches the host now: heard for now, or all the time.
    public var hears: Bool {
        lock.withLock { on || all }
    }

    /// What the window is told of it (protocol/schema.json, host): whether it hears now, and whether all the time, read
    /// together.
    public var told: (listening: Bool, always: Bool) {
        lock.withLock { (on || all, all) }
    }

    /// A piece of the microphone as it goes to the host: itself while heard, else silence as long.
    public func pass(_ piece: [UInt8]) -> [UInt8] {
        hears ? piece : [UInt8](repeating: 0, count: piece.count)
    }

    public func state() -> [String: Any] {
        lock.withLock { ["listening": on, "always": all, "hears": on || all] }
    }
}

/// The user's hand between actions: how many times the user has moved the pointer, clicked, scrolled or typed
/// (events the agent did not make), and how many of those were a click, a scroll or a key press (the user taking
/// over; the pointer only moving is not). Esc is counted apart, as linux/agent.py counts it: every press, and how many
/// of them came within `Hand.twice` seconds of the one before (Esc twice; a third press starts a pair of its own).
/// What Esc does is the core's to decide: one press stops the request under way, two pause the whole session.
public final class Hand {
    public static let twice = 0.5              // seconds within which a second press of Esc makes it Esc twice
    private let cond = NSCondition()
    private var moves = 0
    private var presses = 0
    private var movedAt: Double?
    private var escapes: Int?                  // nil until keys are heard (Input Monitoring allowed)
    private var pairs = 0
    private var lastEscape = -Double.infinity  // when (monotonic seconds) the press that may start a pair came
    private var escapedAt: Double?

    public init() {}

    public func moved(press: Bool = false) {
        cond.lock()
        moves += 1
        presses += press ? 1 : 0
        movedAt = Date().timeIntervalSince1970
        cond.broadcast()
        cond.unlock()
    }

    /// Keys are heard from now on: /esc counts presses instead of answering that it cannot.
    public func hearing() {
        cond.lock()
        escapes = escapes ?? 0
        cond.broadcast()
        cond.unlock()
    }

    /// The user pressed Esc, `now` seconds on a monotonic clock.
    public func escaped(at now: Double) {
        cond.lock()
        escapes = (escapes ?? 0) + 1
        if now - lastEscape < Hand.twice {
            pairs += 1
            lastEscape = -Double.infinity
        } else {
            lastEscape = now
        }
        escapedAt = Date().timeIntervalSince1970
        cond.broadcast()
        cond.unlock()
    }

    /// The user's presses so far, Esc and the rest (clicks, keys): when they change while a batch of steps runs, the
    /// user has stepped in.
    public var pressed: [Int] {
        cond.lock()
        defer { cond.unlock() }
        return [escapes ?? 0, presses]
    }

    /// Once the moves are more than `after`, or `timeout` is up.
    public func wait(after: Int, timeout: Double) -> [String: Any] {
        let deadline = Date(timeIntervalSinceNow: timeout)
        cond.lock()
        defer { cond.unlock() }
        while moves <= after {
            if !cond.wait(until: deadline) {
                break
            }
        }
        return ["moves": moves, "presses": presses, "at": movedAt.map { $0 as Any } ?? NSNull()]
    }

    /// Once the presses of Esc are more than `after`, or `timeout` is up; "escapes" is null while keys are not
    /// heard.
    public func waitEscapes(after: Int, timeout: Double) -> [String: Any] {
        let deadline = Date(timeIntervalSinceNow: timeout)
        cond.lock()
        defer { cond.unlock() }
        while (escapes ?? 0) <= after {
            if !cond.wait(until: deadline) {
                break
            }
        }
        return ["escapes": escapes.map { $0 as Any } ?? NSNull(), "twice": pairs,
                "at": escapedAt.map { $0 as Any } ?? NSNull()]
    }
}

/// The screen still coming to rest after a look: the thread watching it and, once it has, the answer.
final class Resting {
    private let cond = NSCondition()
    private var answer: [String: Any]?

    func finish(_ a: [String: Any]) {
        cond.lock()
        answer = a
        cond.broadcast()
        cond.unlock()
    }

    func wait(_ timeout: Double) -> [String: Any]? {
        let deadline = Date(timeIntervalSinceNow: timeout)
        cond.lock()
        defer { cond.unlock() }
        while answer == nil {
            if !cond.wait(until: deadline) {
                break
            }
        }
        return answer
    }
}

/// The agent's HTTP API, the same as linux/agent.py's except that /run takes the action itself:
///
///     POST /run      {"action": {...}, "settle": true}  -> {"ok": true, "waited": s, "changed": bool, "grabs": n}
///                    (with "shown": true, only until the action has shown: Rest.shown;
///                    "show": {...} puts the overlay up as the action starts, as POST /show does)
///                    {"watch": 2.0}                     a wait that ends as soon as the screen changes and rests
///                    {"action": {...}, "look": true}     answers once the action has taken effect, with "look": the
///                                                       screen as /observe gives it ("format", "width", "tiles",
///                                                       "base", "check" as there)
///     GET  /settled                                     -> {"moved": bool, ...} once the screen has come to rest
///                                                          after the last look
///     GET  /observe[?format=jpeg][&width=N][&elements=1] -> {"image", "format", "screen": [w, h], "scale",
///                                                          "focused", "frontmost", "windows", "clock", "tz",
///                                                          "display", "displays", "front_display"}: the display
///                                                          in use, its size and scale (Display.swift)
///     GET  /observe?tiles=1&base=F[&check=1][&codec=webp] the picture as the squares that changed since picture F
///                                                       (all of them when the agent no longer has F): the answer
///                                                       is the JSON, a newline, then the squares as one PNG (or
///                                                       lossless WebP, asked for and when the desktop writes it)
///                                                       (Tiles.swift's strip); the JSON has "frame" (this
///                                                       picture, the next base), "tiles" (the squares' indices,
///                                                       or "all"), "size": [w, h], "base", and with check
///                                                       "sum" (rgbSum)
///     GET  /watch[?width=N][&check=1][&codec=webp]      the pictures pushed as they change (Push.swift): every
///                                                       square first, then the squares that changed each time
///                                                       the screen comes to rest, while the host keeps it open
///     GET  /observe?tiles=1&push=1 (a look: "push": true) the squares go on the /watch stream, before the
///                                                       answer, which says "pushed" and the picture's "frame"
///     GET  /focus                                       -> {"window": id, "app": name}
///     GET  /element?x=X&y=Y                             -> {"path": [[role, name], ...], "ms"}: the controls at
///                                                          that point, the deepest first, up to their window
///     GET  /near?x=X&y=Y&reach=R[&budget=MS]            -> {"near": [{"role", "label", "value", "frame"}], "ms"}:
///                                                          what says something within R points of that point, on
///                                                          the screen, read for at most MS milliseconds (150
///                                                          unless asked); R as long as the screen's diagonal
///                                                          reads the front app's open menus and popovers, then
///                                                          its focused window whole. "partial": true when the
///                                                          budget or the element limit stopped the reading early
///     GET  /user?after=N                                -> {"moves", "presses", "at"} once the user's hand has
///                                                          moved more than N times (waits up to 20 s); "presses"
///                                                          of them were clicks, scrolls or keys
///     GET  /esc?after=N                                 -> {"escapes", "twice", "at"} once the user has pressed
///                                                          Esc more than N times; "twice" of the presses came
///                                                          within half a second of the one before. Waits up to
///                                                          20 s; "escapes" is null while keys are not heard
///     GET  /health                                      -> {"ok", "version", "redraws", ...}
///     GET  /mic                                         -> the microphone, 16 kHz mono s16le, chunked, until the
///                                                          client goes away; silence while the user is not heard
///     GET  /mic?played=1                                -> where /health has "played", stereo: left the microphone,
///                                                          right what the computer plays (Duplex.swift)
///     GET  /listen, POST /listen {"on"}                 -> {"listening", "always", "hears"}: whether the user is
///                                                          heard (the menu bar and its shortcut set it on a Mac);
///                                                          {"on": false, "unless_within": s} leaves it on if the
///                                                          user asked to be heard in the last s seconds
///     GET  /state                                       -> what the menu bar shows: MenuState.dict()
///     POST /show     {"status", "label", "ring", "box"}  the overlay ({} clears it); {"caption"} alone sets
///                                                          the subtitle at the bottom (the words heard)
///
/// Every point and box of the API is on one display, in its points from its top left, as its picture has them: the
/// display a request names ("display": its id), else the one of the last reading. The agent maps them to the desktop's
/// and back here. Each reading shows the display in use (choose).
public final class Agent {
    public static let version = "0.1"
    /// The routes handle serves, listed in /health: the core asks only these (one it needs and finds missing, it does
    /// without).
    public static let routes = ["POST /run", "GET /observe", "GET /watch", "GET /settled", "GET /focus", "GET /element",
                                "GET /near", "GET /user", "GET /esc", "GET /health", "GET /mic", "GET /state",
                                "GET /listen", "POST /listen", "GET /inbox", "POST /signin", "POST /show",
                                "GET /elements"]
    let desktop: Desktop
    public let hand = Hand()
    public let ear = Ear(always: true)        // a Mac's menu bar sets it from the user's choice (MenuBar)
    public let inbox = Inbox()                // what the user does in the menu, for the core (GET /inbox)
    private let catcher = SignInCatch()       // the browser's answer to a sign-in (POST /signin)
    /// Called when what the menu bar shows may have changed (menuState()), on the changer's thread.
    public var onChange: (() -> Void)?
    private let shownLock = NSLock()           // guards the four below
    private var status = ""                    // the core's last status line (/show)
    private var statusID = ""                  // its id (CoreState)
    private var micStreams = 0                 // open /mic streams: a core is listening
    private var newer = ""                     // the later version the core's update names (/show's providers)
    private let lock = NSLock()                // one action or reading at a time, in the order they come
    private let readings = Readings()          // the controls read, one at a time
    /// How long an answer waits for its reading of the controls at most (Controls.longest; shorter in a test).
    public var readingCap = Controls.longest
    private let state = NSLock()               // guards the fields below
    private var resting: Resting?
    private var seen: (frame: Frame, count: Int)?   // the screen as the last reading showed it: what the model
    //                                                 last decided on, and the redraws that frame shows
    private var sent: (id: Int, picture: Frame)?    // the picture last sent in squares (guarded by `lock`)
    private var nextPicture = Int.random(in: 1..<(1 << 30))   // not 1, so a restarted agent has no old base
    private var viewer: Viewer?                     // the host watching (/watch), guarded by `state`
    private var inUse: Display?                     // the display of the last reading (guarded by `state`): what a
    //                                                 request's points are on when it names none
    private var chosen = ""                         // the display the host chose (switch_display), by its id: "" for
    //                                                 the front window's (guarded by `state`)
    public static let squares = "application/x-kalino-squares"
    public static let pictures = "application/x-kalino-pictures"

    public init(desktop: Desktop) {
        self.desktop = desktop
        ear.changed = { [weak self] in self?.onChange?() }
    }

    /// What the menu bar shows (GET /state answers it too).
    public func menuState() -> MenuState {
        let (line, id, streams, version) = shownLock.withLock { (status, statusID, micStreams, newer) }
        var s = MenuState(listening: ear.listening, always: ear.always, connected: streams > 0, status: line, state: id)
        s.newer = version
        return s
    }

    /// The core's status line from an overlay message, when it carries one (a subtitle or a conversation line does
    /// not); the later version its update names from a providers message.
    func remember(_ what: [String: Any]) {
        if let version = Update.newer(what) {
            let other = shownLock.withLock { () -> Bool in
                defer { newer = version }
                return newer != version
            }
            if other {
                onChange?()
            }
            return
        }
        guard what["status"] != nil || what["label"] != nil || what.isEmpty else {
            return
        }
        let line = [what["status"] as? String, what["label"] as? String].compactMap { $0 }.filter { !$0.isEmpty }
            .joined(separator: Lang.tr(": "))
        let id = what["state"] as? String ?? ""
        shownLock.withLock { (status, statusID) = (line, id) }
        onChange?()
    }

    private func streaming(_ d: Int) {
        shownLock.withLock { micStreams += d }
        onChange?()
    }

    /// The displays now, and the one to show: the host's choice while it is connected, else the display of the front
    /// window, of the pointer, or the main one (Display.choose); remembered as the display of the last reading. With
    /// one display, that one, the front window not looked for.
    func choose() throws -> (list: [Display], shown: Display, front: CGRect?) {
        let list = Display.ordered(desktop.displays())
        let front = list.count > 1 ? desktop.front() : nil
        let pick = state.withLock { chosen }
        guard let shown = Display.choose(list, chosen: pick, front: front, pointer: desktop.pointer()) else {
            throw AgentError.unable("no display to show")
        }
        state.withLock { inUse = shown }
        return (list, shown, front)
    }

    /// What to show and the display it goes on: the one its points are on; that one gone, the one to show now, with
    /// no point of the display gone drawn on it (its ring or box), so words and states still show.
    func shownOn(_ what: [String: Any]) throws -> ([String: Any], Display) {
        do {
            return (what, try display(named: what[Display.key] as? String ?? ""))
        } catch AgentError.unable {
            var what = what
            what.removeValue(forKey: "ring")
            what.removeValue(forKey: "box")
            return (what, try choose().shown)
        }
    }

    /// The display a request's points are on: the one it names by its id, as it is now; else the one of the last
    /// reading (the one to show, before any).
    func display(named id: String) throws -> Display {
        if !id.isEmpty {
            guard let d = desktop.displays().first(where: { $0.id == id }) else {
                throw AgentError.unable("display \(id) is not connected now")
            }
            return d
        }
        if let d = state.withLock({ inUse }) {
            // as it is now: its place or size may have changed; gone, the points read on it go nowhere
            guard let now = desktop.displays().first(where: { $0.id == d.id }) else {
                throw AgentError.unable("the display of the last look is not connected now; observe again")
            }
            return now
        }
        return try choose().shown
    }

    /// The display shown from the next reading on: the one numbered by the step (from 1, as a reading lists them), or
    /// with Display.follow the front window's.
    func switchDisplay(_ step: Action) throws {
        let n = step.int(Display.key) ?? -1
        let list = Display.ordered(desktop.displays())
        let id: String
        if n == Display.follow {
            id = ""
        } else if n >= 1 && n <= list.count {
            id = list[n - 1].id
        } else {
            throw AgentError.unable("there is no display \(n): the computer has \(list.count) (from 1)")
        }
        state.withLock { chosen = id }
    }

    /// Kalino's own island to the point the step names on the display it numbers.
    func moveIsland(_ step: Action) throws {
        let n = step.int(Display.key) ?? -1
        let list = Display.ordered(desktop.displays())
        guard n >= 1 && n <= list.count else {
            throw AgentError.unable("there is no display \(n): the computer has \(list.count) (from 1)")
        }
        let at = (step.args[Display.atKey] as? [Any])?.compactMap { Wire.number($0) }.map { min(max($0, 0), 1) } ?? []
        guard at.count == 2 else {
            throw AgentError.bad("move_island needs \(Display.atKey): [x, y] as fractions of the display")
        }
        let d = list[n - 1]
        guard try desktop.moveIsland(to: (d.x + at[0] * d.w, d.y + at[1] * d.h)) else {
            throw AgentError.unable("there is no island to move")
        }
    }

    /// The overlay's ring and box moved from the display onto the desktop.
    static func shownOnDesktop(_ what: [String: Any], _ on: Display) -> [String: Any] {
        var out = what
        if let ring = what["ring"] as? [Any], ring.count == 2, let x = Wire.number(ring[0]),
           let y = Wire.number(ring[1]) {
            let p = on.onDesktop(x, y)
            out["ring"] = [p.x, p.y]
        }
        if let b = (what["box"] as? [Any])?.compactMap({ Wire.number($0) }), b.count == 4 {
            let p = on.onDesktop(b[0], b[1])
            out["box"] = [p.x, p.y, b[2] * on.unit, b[3] * on.unit]
        }
        return out
    }

    /// The frames of a list of controls, or of what is near a point, as the display has them.
    static func framesOnDisplay(_ list: [[String: Any]], _ on: Display) -> [[String: Any]] {
        list.map { item in
            guard let f = item["frame"] as? [String: Any] else {
                return item
            }
            var out = item
            out["frame"] = on.boxOnDisplay(f)
            return out
        }
    }

    /// A reading of the list of controls (Desktop.elements) with its frames as the display has them.
    static func listOnDisplay(_ list: [String: Any], _ on: Display) -> [String: Any] {
        var out = list
        if let found = list["elements"] as? [[String: Any]] {
            out["elements"] = framesOnDisplay(found, on)
        }
        return out
    }

    /// Whether an action does nothing but switch the display shown or move Kalino's own island: no screen to wait for.
    static func switching(_ a: Action?) -> Bool {
        a.map { $0.steps.allSatisfy { [Display.switchKind, Display.islandKind].contains($0.kind) } } ?? false
    }

    public func handle(_ req: HTTPRequest) -> HTTPResponse {
        do {
            switch (req.method, req.path) {
            case ("POST", "/run"):
                return answer(try run(try Wire.decode(req.body)))
            case ("GET", "/observe"):
                return answer(try locked {
                    try reading(nil, seen: 0, ask: PictureAsk(req.query), elements: Wire.flag(req.query["elements"]))
                })
            case ("GET", "/watch"):
                let v = Viewer(width: Int(req.query["width"] ?? "0") ?? 0, check: Wire.flag(req.query["check"]),
                               webp: req.query["codec"] == "webp")
                try locked {
                    try push(to: v, all: true)          // the whole picture first, so the host starts from it
                }
                state.lock()
                viewer?.close()
                viewer = v
                state.unlock()
                Thread { [self] in pushing(v) }.start()
                return .stream(contentType: Agent.pictures) { [self] write in
                    while v.open {
                        if let m = v.take(timeout: 5) {
                            let ok = write(m)
                            v.done()
                            if !ok {
                                break
                            }
                        } else if !write([0, 0, 0, 0]) {     // a heartbeat: finds a host that has gone away
                            break
                        }
                    }
                    v.close()
                    state.lock()
                    if viewer === v {
                        viewer = nil
                    }
                    state.unlock()
                }
            case ("GET", "/settled"):
                return .ok(rested())
            case ("GET", "/elements"):                  // the controls with no picture: what a wait polls
                return .ok(try locked {
                    let on = try display(named: "")
                    let listing = readings.begin { [desktop] in desktop.elements(on: on) }
                    let f = desktop.focus()
                    return Agent.listOnDisplay(listed(listing), on).merging(["focused": f.window, "frontmost": f.app]) {
                        a, _ in a
                    }
                })
            case ("GET", "/focus"):
                let f = locked { desktop.focus() }
                return .ok(["window": f.window, "app": f.app])
            case ("GET", "/element"):
                let t0 = monotonic()
                let (x, y) = (Double(req.query["x"] ?? "") ?? -1, Double(req.query["y"] ?? "") ?? -1)
                let p = try display(named: req.query[Display.key] ?? "").onDesktop(x, y)
                let path = locked {
                    readings.begin { [desktop] in desktop.controls(x: p.x, y: p.y) }?.wait(cap: readingCap) ?? []
                }
                return .ok(["path": path, "ms": ((monotonic() - t0) * 10_000).rounded() / 10])
            case ("GET", "/near"):
                let t0 = monotonic()
                let asked = NearAsk(req.query)
                let on = try display(named: req.query[Display.key] ?? "")
                let p = on.onDesktop(asked.x, asked.y)
                let ask = NearAsk(x: p.x, y: p.y, reach: asked.reach * on.unit, budget: asked.budget)
                let read = locked {
                    readings.begin { [desktop] in desktop.near(ask, on: on) }?.wait(cap: ask.budget + readingCap)
                } ?? Nearby(partial: true)
                var answer: [String: Any] = ["near": Agent.framesOnDisplay(read.found, on),
                                             "ms": ((monotonic() - t0) * 10_000).rounded() / 10]
                if read.partial {
                    answer["partial"] = true
                }
                return .ok(answer)
            case ("GET", "/user"):
                return .ok(hand.wait(after: Int(req.query["after"] ?? "0") ?? 0, timeout: 20))
            case ("GET", "/esc"):
                return .ok(hand.waitEscapes(after: Int(req.query["after"] ?? "0") ?? 0, timeout: 20))
            case ("GET", "/health"):
                var h: [String: Any] = ["ok": true, "version": Agent.version, "redraws": desktop.redraws != nil,
                                        "played": desktop.playing != nil, "routes": Agent.routes,
                                        Display.listKey: Display.ordered(desktop.displays()).map { $0.json }]
                h.merge(desktop.health()) { _, d in d }
                return .ok(h)
            case ("GET", "/mic"):
                guard let mic = desktop.microphone else {
                    return .json(["ok": false, "error": "no microphone"], status: 404)
                }
                let playing = Wire.flag(req.query["played"]) ? desktop.playing : nil
                return .stream(contentType: "audio/L16; rate=16000; channels=\(playing == nil ? 1 : 2)") { [ear] write in
                    self.streaming(1)
                    defer {
                        Loudness.shared.heed(true)                   // the next host may be one that does not say
                        self.streaming(-1)
                    }
                    if let playing {
                        try? Duplex.stream(mic, playing) { write(ear.pass($0)) }
                    } else {
                        try? mic { write(ear.pass($0)) }
                    }
                }
            case ("GET", "/state"):
                return .ok(menuState().dict())
            case ("GET", "/listen"):
                return .ok(ear.state())
            case ("POST", "/listen"):
                let body = try Wire.decode(req.body)
                if let within = Wire.number(body["unless_within"]), !Wire.flag(body["on"]) {
                    ear.stop(unlessAskedWithin: within)
                } else {
                    ear.listen(Wire.flag(body["on"]))
                }
                return .ok(ear.state())
            case ("GET", "/inbox"):
                return .ok(inbox.wait(after: Int(req.query["after"] ?? "-1") ?? -1, timeout: 20))
            case ("POST", "/signin"):
                let body = try Wire.decode(req.body)
                guard let url = body["url"] as? String, url.hasPrefix("https://"),
                      let port = Wire.int(body["port"]), (1024...65535).contains(port),
                      let path = body["path"] as? String, path.hasPrefix("/") else {
                    throw AgentError.bad("a sign-in needs an https url, a port from 1024 up and a path")
                }
                try catcher.listen(port: UInt16(port), path: path, inbox: inbox)
                guard desktop.open(url) else {
                    throw AgentError.unable("cannot open the sign-in page")
                }
                return .ok(["ok": true])
            case ("POST", "/show"):
                let what = try Wire.decode(req.body)
                if let voice = what["voice"] {
                    Loudness.shared.heed(Wire.flag(voice))
                } else {
                    remember(what)
                    let (shown, on) = try shownOn(what)
                    desktop.show(Agent.shownOnDesktop(shown, on), on: on)
                }
                return .ok(["ok": true])
            default:
                return .json(["ok": false, "error": "not found"], status: 404)
            }
        } catch let e as AgentError {
            if case .bad = e {
                return .json(["ok": false, "error": e.description], status: 400)
            }
            if case .stale = e {
                return .ok(["ok": false, "stale": true, "error": e.description])
            }
            return .ok(["ok": false, "error": e.description])
        } catch {
            return .ok(["ok": false, "error": "\(error)"])
        }
    }

    /// An answer carrying squares (its own "strip", or its look's) goes as its JSON, a newline and the squares'
    /// bytes as they are, with no base64; any other as JSON.
    func answer(_ d: [String: Any]) -> HTTPResponse {
        var d = d
        if var look = d["look"] as? [String: Any], let bytes = look.removeValue(forKey: "strip") as? [UInt8] {
            d["look"] = look
            return .bytes(contentType: Agent.squares, Wire.encode(d) + [10] + bytes)
        }
        if let bytes = d.removeValue(forKey: "strip") as? [UInt8] {
            return .bytes(contentType: Agent.squares, Wire.encode(d) + [10] + bytes)
        }
        return .ok(d)
    }

    private func locked<T>(_ body: () throws -> T) rethrows -> T {
        lock.lock()
        defer { lock.unlock() }
        return try body()
    }

    /// The list of controls a reading began (`listing`) as an answer carries it, waited for at most `readingCap`: none,
    /// marked partial, when it had not ended by then or did not begin (one before it still going).
    private func listed(_ listing: Reading<[String: Any]>?) -> [String: Any] {
        listing?.wait(cap: readingCap) ?? ["elements": [Any](), "elements_partial": true]
    }

    private func redrawCount() -> Int {
        desktop.redraws?.now.count ?? 0
    }

    /// The screen for the host: the picture of the display in use, its size, the windows, the focus and the clock,
    /// and the displays. `shot`: a picture already taken, of the display it names, which is shown when that is still
    /// the one in use. Called holding `lock`.
    func reading(_ shot: (frame: Frame, on: Display)?, seen count: Int, ask: PictureAsk, elements: Bool) throws
        -> [String: Any] {
        let t0 = monotonic()
        let choice = try choose()
        var frame: Frame
        var shows = count
        let on: Display
        if let shot, shot.on.id == choice.shown.id {
            (frame, on) = (shot.frame, shot.on)
        } else {
            shows = redrawCount()
            on = choice.shown
            frame = try desktop.grab(on)
        }
        // the list read while the picture is made, as Linux's agent reads it: the answer waits for the longer of both,
        // the list at most readingCap
        let listing = elements ? readings.begin { [desktop] in desktop.elements(on: on) } : nil
        state.lock()
        seen = (frame, shows)
        inUse = on
        state.unlock()
        let picture = try desktop.composed(frame, on: on, width: ask.width)
        var out: [String: Any]
        if ask.tiles && ask.push, let v = watching(width: ask.width) {
            let (head, bytes) = try squares(picture, base: sent?.id ?? 0, check: v.check, webp: v.webp)
            v.send(head: head, squares: bytes)
            out = ["pushed": true, "frame": head["frame"]!]
        } else if ask.tiles {
            var (head, bytes) = try squares(picture, base: ask.base, check: ask.check, webp: ask.webp)
            head["strip"] = bytes
            out = head
        } else {
            out = try whole(picture, jpeg: ask.jpeg)
        }
        let t1 = monotonic()
        let s = on.size
        let f = desktop.focus()
        let front = choice.list.count == 1 ? choice.list[0].id
            : choice.front.flatMap { Display.holding(choice.list, $0) }?.id ?? ""
        out.merge(["screen": [s.width, s.height], "scale": on.scale, "focused": f.window, "frontmost": f.app,
                   "windows": desktop.windows().map { on.boxOnDisplay($0) }, "picture_ms": millis(t1 - t0),
                   "clock": wallClock(), "tz": TimeZone.current.identifier, Display.key: on.id,
                   Display.listKey: choice.list.map { $0.json }, Display.frontKey: front]) { a, _ in a }
        if elements {
            out.merge(Agent.listOnDisplay(listed(listing), on)) { a, _ in a }
        }
        out["ms"] = millis(monotonic() - t0)
        return out
    }

    /// The whole picture as JPEG or PNG, base64 in the JSON.
    func whole(_ picture: Frame, jpeg: Bool) throws -> [String: Any] {
        let image = try desktop.encode(picture, as: jpeg ? .jpeg : .png)
        return ["image": Data(image).base64EncodedString(), "format": PictureFormat.of(image).rawValue]
    }

    /// The squares of the picture that changed since picture `base` (all of them when that is not the one last
    /// sent, or is of another size), written in bands on several cores at once (WebP, or PNG), with each band's
    /// length in "parts". None changed: the picture is the one sent, under its number.
    /// Called holding `lock`.
    func squares(_ picture: Frame, base: Int, check: Bool, webp: Bool) throws -> ([String: Any], [UInt8]) {
        var tiles: [Int]?
        if let sent, sent.id == base, sent.picture.width == picture.width, sent.picture.height == picture.height {
            tiles = changedTiles(sent.picture, picture)
            if tiles!.isEmpty {
                var head: [String: Any] = ["frame": base, "base": base, "format": "png", "tiles": [Int](),
                                           "size": [picture.width, picture.height]]
                if check {
                    head["sum"] = Int(rgbSum(picture))
                }
                return (head, [])
            }
        }
        let (columns, rows) = tileGrid(picture.width, picture.height)
        let these = tiles ?? Array(0..<(columns * rows))
        let format: PictureFormat = webp ? .webp : .png
        let (bytes, parts) = try written(strip(picture, these)) { try desktop.encode($0, as: format) }
        let id = nextPicture
        nextPicture += 1
        sent = (id, picture)
        var head: [String: Any] = ["frame": id, "base": tiles == nil ? 0 : base,
                                   "format": PictureFormat.of(bytes).rawValue, "parts": parts,
                                   "tiles": tiles.map { $0 as Any } ?? "all", "size": [picture.width, picture.height]]
        if check {
            head["sum"] = Int(rgbSum(picture))
        }
        return (head, bytes)
    }

    /// The host watching, when it takes pictures of this width.
    func watching(width: Int) -> Viewer? {
        state.lock()
        defer { state.unlock() }
        guard let v = viewer, v.open, v.width == width else {
            return nil
        }
        return v
    }

    /// The screen now, pushed to a watching host as the squares that changed (every square with `all`); nothing
    /// when none did. Called holding `lock`.
    func push(to v: Viewer, all: Bool) throws {
        let on = try display(named: "")
        let picture = try desktop.composed(try desktop.grab(on), on: on, width: v.width)
        let (head, bytes) = try squares(picture, base: all ? 0 : sent?.id ?? 0, check: v.check, webp: v.webp)
        if all || !(head["tiles"] as? [Int] ?? []).isEmpty {
            v.send(head: head, squares: bytes)
        }
    }

    /// While a host watches: each time the screen is redrawn and then holds still for Timing.lookRest (or has
    /// gone on being redrawn for Timing.pushEvery), the squares that changed go to it, once the last picture is
    /// through. Without redraws the screen is looked at every Timing.pushEvery.
    func pushing(_ v: Viewer) {
        var count = redrawCount()
        while v.open {
            if let redraws = desktop.redraws {
                if redraws.now.count == count {
                    redraws.wait(after: count, timeout: 1)
                    continue
                }
                let first = monotonic()
                while v.open {
                    let (c, at) = redraws.now
                    let t = monotonic()
                    if t - at >= Timing.lookRest || t - first >= Timing.pushEvery {
                        count = c
                        break
                    }
                    redraws.wait(after: c, timeout: min(at + Timing.lookRest, first + Timing.pushEvery) - t)
                }
            } else {
                Thread.sleep(forTimeInterval: Timing.pushEvery)
            }
            v.drained(timeout: 5)
            guard v.open, watching(width: v.width) === v else {
                return
            }
            lock.lock()
            try? push(to: v, all: false)
            lock.unlock()
        }
    }

    /// Run an action's steps in order, its points on the display `on`: a wait inside a seq is a pause, and a switch of
    /// display has the readings after it show another. The user pressing Esc, a key or a button while it runs stops it
    /// there, here on the Mac: the steps after that do not run. An action whose keys are for a window (Action.window)
    /// runs only with that window in front, read right before each step: else nothing more of it runs (window_changed;
    /// a window that came up between the host's look and the keys, the review of 12-25).
    func perform(_ a: Action, on: Display) throws {
        let before = hand.pressed
        for (k, step) in a.onDesktop(on).steps.enumerated() {
            if k > 0 && hand.pressed != before {
                throw AgentError.unable("the user pressed Esc, a key or a button: the steps from step \(k + 1) on "
                                        + "did not run")
            }
            if !a.window.isEmpty {
                let front = desktop.focus().window
                if front != a.window {
                    throw AgentError.unable("window_changed: the keys are for \(a.window), and \(front) is in front")
                }
            }
            if step.kind == "wait" {
                Thread.sleep(forTimeInterval: max(0, step.number("seconds") ?? 0))
            } else if step.kind == Display.switchKind {
                try switchDisplay(step)
            } else if step.kind == Display.islandKind {
                try moveIsland(step)
            } else {
                try desktop.perform(step)
            }
        }
    }

    func run(_ req: [String: Any]) throws -> [String: Any] {
        let watch = Wire.number(req["watch"]) ?? 0
        let action = try req["action"].map { try Action(json: $0) }
        if let action, action.kind == "wait" {
            throw AgentError.bad("a wait is {\"watch\": seconds}")
        }
        let on = try display(named: action?.display ?? "")
        if let show = req["show"] as? [String: Any] {     // the overlay goes up as the action starts, in one call
            desktop.show(Agent.shownOnDesktop(show, on), on: on)
        }
        lock.lock()
        defer { lock.unlock() }
        _ = rested()                             // a screen still coming to rest after a look: that ends first
        if Wire.flag(req["look"]) && watch == 0 {
            return try actAndLook(action, on: on, ask: PictureAsk(req), elements: Wire.flag(req["elements"]))
        }
        if let action, Agent.switching(action) {      // nothing on the screen changes: the next reading shows it
            try perform(action, on: on)
            return ["ok": true, "waited": 0.0, "changed": true]
        }
        let settle = Wire.flag(req["settle"])
        let shown = Wire.flag(req["shown"])
        var before: Frame?
        var count = 0
        state.lock()
        let last = seen
        state.unlock()
        if watch > 0, let last {                 // a wait runs from the picture the model decided on
            (before, count) = (last.frame, last.count)
        } else if settle || watch > 0 {
            count = redrawCount()
            before = try desktop.grab(on)
        }
        let busy = desktop.redraws?.busy(at: monotonic())
        if let action {
            try perform(action, on: on)
        }
        var out: [String: Any] = ["ok": true, "waited": 0.0, "changed": false]
        if let went = action?.cutShort {
            out["scrolled"] = went
        }
        if let before {
            let r = Rest(before: before, seen: count, redraws: desktop.redraws, busy: busy,
                         grab: { [desktop] in try desktop.grab(on) })
            let waited: Double
            if watch > 0 {                       // a wait: until the screen changes, at most `watch` seconds
                waited = try r.until(rest: Timing.rest, noChange: watch, longest: watch + Timing.longest)
            } else if shown {                    // a step of a run: only until it has shown
                waited = try r.shown()
            } else {
                waited = try r.until(rest: Timing.rest, noChange: Timing.noChange, longest: Timing.longest)
            }
            out["waited"] = waited
            out["changed"] = r.changed
            out["grabs"] = r.grabs
        }
        return out
    }

    /// Run an action and look at the screen as soon as it has taken effect: once it has changed and held still
    /// for Timing.lookRest, or not changed for Timing.lookNoChange. A thread goes on watching until the screen
    /// comes to rest, and /settled says whether it moved on from the look. Called holding the lock.
    func actAndLook(_ action: Action?, on: Display, ask: PictureAsk, elements: Bool = false) throws -> [String: Any] {
        let t0 = monotonic()
        if let action, Agent.switching(action) {      // nothing to wait for: the reading shows the other display
            try perform(action, on: on)
            let done = Resting()
            done.finish(["moved": false, "waited": 0.0, "changed": false])
            state.withLock { resting = done }
            let reading = try self.reading(nil, seen: 0, ask: ask, elements: elements)
            return ["ok": true, "waited": 0.0, "changed": true, "grabs": 1, "look": reading,
                    "phases": ["before": 0.0, "act": millis(monotonic() - t0)]]
        }
        let count = redrawCount()
        let before = try desktop.grab(on)
        let t1 = monotonic()
        let busy = desktop.redraws?.busy(at: t1)
        if let action {
            try perform(action, on: on)
        }
        let t2 = monotonic()
        let r = Rest(before: before, seen: count, redraws: desktop.redraws, busy: busy,
                     grab: { [desktop] in try desktop.grab(on) })
        let waited = try r.until(rest: Timing.lookRest, noChange: Timing.lookNoChange, longest: Timing.longest)
        let look = r.latest                      // small changes too: a ticked box, a digit typed
        let (grabs, changed) = (r.grabs, r.changed)
        let reading = try self.reading((look, on), seen: r.seen, ask: ask, elements: elements)
        let watching = Resting()
        state.lock()
        resting = watching
        state.unlock()
        Thread {
            var answer: [String: Any]
            do {
                let more = try r.until(rest: Timing.rest, noChange: Timing.afterLookNoChange, longest: Timing.longest)
                answer = ["moved": KalinoCore.changed(r.latest, look, small: Timing.small, skip: r.busy), "waited": more,
                          "changed": r.changed, "grabs": r.grabs]
            } catch {
                answer = ["moved": true, "waited": 0.0, "changed": true]
            }
            watching.finish(answer)
        }.start()
        return ["ok": true, "waited": waited, "changed": changed, "grabs": grabs, "look": reading,
                "phases": ["before": millis(t1 - t0), "act": millis(t2 - t1)]]
    }

    /// The answer for the last look, once its screen has come to rest (at once when there is none).
    func rested() -> [String: Any] {
        state.lock()
        let r = resting
        state.unlock()
        return r?.wait(10) ?? ["moved": false, "waited": 0.0, "changed": false]
    }
}

/// How the host wants a picture: JPEG or PNG, shrunk to a width, or as the squares that changed since picture
/// `base`, with a sum to check them by, or pushed on the /watch stream. From /observe's query or a /run's body.
public struct PictureAsk {
    public var jpeg = false
    public var width = 0
    public var tiles = false
    public var base = 0
    public var check = false
    public var push = false
    public var webp = false        // the squares as lossless WebP ("codec": "webp"), else PNG

    public init(_ query: [String: String]) {
        jpeg = query["format"] == "jpeg"
        width = Int(query["width"] ?? "0") ?? 0
        tiles = Wire.flag(query["tiles"])
        base = Int(query["base"] ?? "0") ?? 0
        check = Wire.flag(query["check"])
        push = Wire.flag(query["push"])
        webp = query["codec"] == "webp"
    }

    public init(_ body: [String: Any]) {
        jpeg = body["format"] as? String == "jpeg"
        width = Wire.int(body["width"]) ?? 0
        tiles = Wire.flag(body["tiles"])
        base = Wire.int(body["base"]) ?? 0
        check = Wire.flag(body["check"])
        push = Wire.flag(body["push"])
        webp = body["codec"] as? String == "webp"
    }
}

/// How a picture is written. The host tells them apart by their first bytes.
public enum PictureFormat: String {
    case jpeg, png, webp

    /// The format written bytes are in ("png" for none).
    public static func of(_ bytes: [UInt8]) -> PictureFormat {
        if bytes.starts(with: [0xFF, 0xD8]) {
            return .jpeg
        }
        if bytes.count >= 12 && bytes[0..<4] == [0x52, 0x49, 0x46, 0x46] && bytes[8..<12] == [0x57, 0x45, 0x42, 0x50] {
            return .webp
        }
        return .png
    }
}

/// Seconds as milliseconds to a tenth, as the agent reports how long its parts took.
func millis(_ seconds: Double) -> Double {
    (seconds * 10000).rounded() / 10
}

/// The wall clock, ISO 8601 with the offset, to the second.
func wallClock() -> String {
    let f = ISO8601DateFormatter()
    f.timeZone = TimeZone.current
    f.formatOptions = [.withInternetDateTime]
    return f.string(from: Date())
}
