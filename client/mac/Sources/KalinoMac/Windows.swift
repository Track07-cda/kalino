#if os(macOS)
import AppKit
import ApplicationServices
import CoreGraphics
import Foundation
import KalinoCore

/// The window server's id of the window an accessibility element stands for. Private, and used by window managers
/// for years; without it the focused window is matched by its app and its place instead.
@_silgen_name("_AXUIElementGetWindow")
@discardableResult
func _AXUIElementGetWindow(_ element: AXUIElement, _ id: inout CGWindowID) -> AXError

/// Windows, focus, controls and apps, read from the window server and the Accessibility API.
final class Windows {
    private let lock = NSLock()
    private let named = Refs<AXUIElement>(hash: { Int(bitPattern: CFHash($0)) }, same: { CFEqual($0, $1) })
    var page: Place?                                  // where the conversation's page shows (WebPanel)
    /// The longest one Accessibility message may take, on every element read: an app that answers late or never (a
    /// file dialog in front, 12-28) holds up no reading longer than this a message. Without it an element answers in
    /// up to the system's own timeout, about 6 s, and one set on an app's element is not its children's.
    static let patience: Float = 0.25

    init() {
        AXUIElementSetMessagingTimeout(AXUIElementCreateSystemWide(), Windows.patience)   // the process's own default
        NotificationCenter.default.addObserver(forName: NSApplication.willTerminateNotification, object: nil,
                                               queue: nil) { [weak self] _ in
            self?.webControlsEnd()
        }
    }

    /// Every active display's box together, in points from the top left of the main display: where a click reaches.
    static var desktop: CGRect {
        var count: UInt32 = 0
        var ids = [CGDirectDisplayID](repeating: 0, count: 16)
        guard CGGetActiveDisplayList(16, &ids, &count) == .success, count > 0 else {
            return CGDisplayBounds(CGMainDisplayID())
        }
        return ids.prefix(Int(count)).map { CGDisplayBounds($0) }.reduce(CGRect.null) { $0.union($1) }
    }

    static func hex(_ id: CGWindowID) -> String {
        id == 0 ? "" : String(format: "0x%08x", id)
    }

    /// The windows on the screen, front to back, as the window server describes them, each with its level and its box
    /// in points from the top left of the main display.
    private func onScreen() -> [(window: [String: Any], level: Int, box: CGRect)] {
        let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
            as? [[String: Any]] ?? []
        return all.compactMap { w in
            guard let level = w[kCGWindowLayer as String] as? Int,
                  let bounds = w[kCGWindowBounds as String] as? [String: Any],
                  let box = CGRect(dictionaryRepresentation: bounds as CFDictionary),
                  (w[kCGWindowAlpha as String] as? Double ?? 1) > 0 else {
                return nil
            }
            return (w, level, box)
        }
    }

    /// Ordinary windows on screen, front to back, in points from the top left of the main display.
    func list() -> [[String: Any]] {
        onScreen().compactMap { w, level, box in
            guard level == 0, let number = w[kCGWindowNumber as String] as? Int, box.width > 1, box.height > 1 else {
                return nil
            }
            return ["id": Windows.hex(CGWindowID(number)), "app": w[kCGWindowOwnerName as String] as? String ?? "",
                    "title": w[kCGWindowName as String] as? String ?? "", "x": box.minX, "y": box.minY,
                    "w": box.width, "h": box.height, "pid": w[kCGWindowOwnerPID as String] as? Int ?? 0]
        }
    }

    // ----------------------------------------------------------------------------------------------- menu bar

    /// The menu bar in `strip` (points from the top left of the main display) as the window server has it: its own
    /// window (nil: it is not on the screen, hidden) and its icons', each with the process it belongs to. The icons'
    /// own up to macOS 15, Control Center's on 26; on 27 the bar is one window and no icon is listed. A window wider
    /// than the bar holds no icon: with one, the apps that tidy the bar push icons off its end.
    func menuBar(in strip: CGRect) -> (bar: CGRect?, icons: [(owner: pid_t, box: CGRect)]) {
        let bar = Int(CGWindowLevelForKey(.mainMenuWindow)), icon = Int(CGWindowLevelForKey(.statusWindow))
        let here = onScreen().filter { _, level, box in
            (level == bar || level == icon) && (strip.minY...strip.maxY).contains(box.midY)
                && box.height <= strip.height + 8 && box.minX >= strip.minX && box.maxX <= strip.maxX + 1
        }
        return (here.first { $0.level == bar && $0.box.width >= strip.width - 1 }?.box,
                here.filter { $0.level == icon && $0.box.width > 1 && $0.box.width < strip.width }
                    .map { (pid_t($0.window[kCGWindowOwnerPID as String] as? Int ?? 0), $0.box) })
    }

    /// Where the menus of the app `pid` end in the main display's menu bar, in points from its left; nil when the app
    /// does not say, or has them on another display.
    func menusEnd(_ pid: pid_t) -> Double? {
        let read = { (el: AXUIElement, name: String) -> CFTypeRef? in
            var value: CFTypeRef?
            return AXUIElementCopyAttributeValue(self.timed(el), name as CFString, &value) == .success ? value : nil
        }
        guard let bar = read(AXUIElementCreateApplication(pid), kAXMenuBarAttribute),
              CFGetTypeID(bar) == AXUIElementGetTypeID() else {
            return nil
        }
        let corner = read(bar as! AXUIElement, kAXPositionAttribute).flatMap { point($0) } ?? .zero
        guard abs(corner.x) < 1, abs(corner.y) < 50 else {           // the main display's top left is (0, 0)
            return nil
        }
        let menus = read(bar as! AXUIElement, kAXChildrenAttribute) as? [AXUIElement] ?? []
        for menu in menus.suffix(3).reversed() {
            if let at = read(menu, kAXPositionAttribute).flatMap({ point($0) }),
               let extent = read(menu, kAXSizeAttribute).flatMap({ size($0) }), extent.width > 0 {   // the last shown
                return at.x + extent.width
            }
        }
        return nil
    }

    /// The app with the keyboard focus and its focused window; asked to show its pages' controls (webControls).
    private func focusedApp() -> (pid: pid_t, name: String)? {
        let system = timed(AXUIElementCreateSystemWide())
        var value: CFTypeRef?
        if AXUIElementCopyAttributeValue(system, kAXFocusedApplicationAttribute as CFString, &value) == .success,
           let v = value, CFGetTypeID(v) == AXUIElementGetTypeID() {
            var pid: pid_t = 0
            if AXUIElementGetPid(v as! AXUIElement, &pid) == .success {
                webControls(pid)
                return (pid, NSRunningApplication(processIdentifier: pid)?.localizedName ?? "")
            }
        }
        guard let app = NSWorkspace.shared.frontmostApplication else {
            return nil
        }
        webControls(app.processIdentifier)
        return (app.processIdentifier, app.localizedName ?? "")
    }

    /// The processes asked to show their pages' controls (webControls), each with what it was asked and whether it
    /// showed them already as Kalino asked (nil: it did not say), and those being asked now.
    private var webAsked: [pid_t: (asks: String, found: Bool?)] = [:]
    private var webAsking = Set<pid_t>()

    /// Chromium's browsers, by their bundle ids' starts: Chrome, Edge, Brave, Arc, Vivaldi, Opera, Chromium.
    private static let chromium = ["com.google.Chrome", "com.microsoft.edgemac", "com.brave.Browser",
                                   "company.thebrowser.", "com.vivaldi.Vivaldi", "com.operasoftware.Opera",
                                   "org.chromium.Chromium"]

    /// A browser built on Chromium shows the controls of its pages to another program only while a screen reader asks
    /// for them, as VoiceOver does (AXEnhancedUserInterface); an app built on Electron, while one asks as Electron
    /// has it (AXManualAccessibility). Safari always shows them. Without them a click that names what it clicks is
    /// neither aimed nor checked on a page, and the model, shown none of the page's controls, guesses where they are:
    /// on 12-27 a calculator on a page in Chrome got 9 and 6 pressed on the row of 1, and every search opened a new
    /// tab. Chrome showed them in the night of 12-26 while something else had asked; started again, it did not.
    /// Asked once for each process that answered (one busy, starting or drawing, is asked again the next time, as is
    /// one asked before Kalino may use Accessibility); an app that has no such setting ignores it. How it stood is
    /// read first: as Kalino ends, each is left as Kalino found it (webControlsEnd).
    private func webControls(_ pid: pid_t) {
        guard pid != ProcessInfo.processInfo.processIdentifier,
              lock.withLock({ webAsked[pid] == nil && webAsking.insert(pid).inserted }) else {
            return
        }
        let app = timed(AXUIElementCreateApplication(pid))
        let id = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier ?? ""
        let asks = Windows.chromium.contains { id.hasPrefix($0) } ? "AXEnhancedUserInterface" : "AXManualAccessibility"
        var was: CFTypeRef?
        let found = AXUIElementCopyAttributeValue(app, asks as CFString, &was) == .success ? was as? Bool : nil
        let answer = AXUIElementSetAttributeValue(app, asks as CFString, kCFBooleanTrue)
        lock.withLock {
            webAsking.remove(pid)
            // asked again the next time: one busy (cannotComplete), one asked before Kalino may use Accessibility
            // (apiDisabled: the user grants it as Kalino starts for the first time), one whose app was not known yet
            if answer != .cannotComplete && answer != .apiDisabled && !id.isEmpty {
                webAsked[pid] = (asks, found)
            }
        }
    }

    /// As Kalino ends, each process asked to show its pages' controls that still runs is told it no longer needs to,
    /// as VoiceOver tells it when it stops: Chrome would otherwise keep every page's whole tree, as a screen reader
    /// wants it, until it quits. Not one that showed them already as Kalino asked (a screen reader, or another
    /// assistant, had asked), nor any while VoiceOver runs: it reads them still.
    private func webControlsEnd() {
        guard !NSWorkspace.shared.isVoiceOverEnabled else {
            return
        }
        let asked = lock.withLock { webAsked }
        for (pid, was) in asked where was.found != true && NSRunningApplication(processIdentifier: pid) != nil {
            AXUIElementSetAttributeValue(timed(AXUIElementCreateApplication(pid)), was.asks as CFString,
                                         kCFBooleanFalse)
        }
    }

    /// An element whose messages wait at most `patience` for their answer.
    private func timed(_ el: AXUIElement) -> AXUIElement {
        AXUIElementSetMessagingTimeout(el, Windows.patience)
        return el
    }

    private func focusedWindowElement(_ pid: pid_t) -> AXUIElement? {
        let app = timed(AXUIElementCreateApplication(pid))
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(app, kAXFocusedWindowAttribute as CFString, &value) == .success,
              let v = value, CFGetTypeID(v) == AXUIElementGetTypeID() else {
            return nil
        }
        return timed(v as! AXUIElement)
    }

    /// The focused window's id ("" when none) and the focused app's name.
    func focus() -> (window: String, app: String) {
        guard let app = focusedApp() else {
            return ("", "")
        }
        if let win = focusedWindowElement(app.pid) {
            var id: CGWindowID = 0
            if _AXUIElementGetWindow(win, &id) == .success, id != 0 {
                return (Windows.hex(id), app.name)
            }
        }
        // Without Accessibility: the app's frontmost window.
        let front = list().first { ($0["pid"] as? Int) == Int(app.pid) }
        return (front?["id"] as? String ?? "", app.name)
    }

    // ---------------------------------------------------------------------------------------------- controls

    private static let wanted: [String] = [kAXRoleAttribute, kAXTitleAttribute, kAXDescriptionAttribute,
                                           kAXValueAttribute, kAXPositionAttribute, kAXSizeAttribute,
                                           kAXSelectedAttribute, kAXChildrenAttribute, kAXSubroleAttribute]

    /// The front window's controls as the model is shown them beside each screenshot (Controls), with its app's open
    /// menus and popups first (Nearby.front, as /near reads a whole window), each named by its ref (Refs), which a
    /// click or typing may give in place of a point: its role, label and value, whether it is selected, and the part
    /// of it shown on `screen` (the display in use), in points from the top left of the main display. None while this
    /// app has the focus.
    func elements(on screen: CGRect) -> [String: Any] {
        let start = monotonic()
        return Controls.answer(Controls.read(roots: front(on: screen) ?? [], screen: screen, start: start) {
            seen($0)
        }, refs: named)
    }

    private static let upward: [String] = [kAXRoleAttribute, kAXTitleAttribute, kAXDescriptionAttribute,
                                           kAXValueAttribute, kAXParentAttribute, kAXSubroleAttribute]

    /// The controls at a point of the screen (in points), the deepest first, up to their window: [[role, name]],
    /// the name being the title, else the description, else the value. Our own windows are looked through: when the
    /// point hits one, the app of the frontmost other window there is asked.
    func controls(x: Double, y: Double) -> [[String]] {
        var at = under(x, y)
        var path: [[String]] = []
        while let el = at.map(timed), path.count < 12 {
            var values: CFArray?
            guard AXUIElementCopyMultipleAttributeValues(el, Windows.upward as CFArray, AXCopyMultipleAttributeOptions(),
                                                         &values) == .success,
                  let v = values as? [Any], v.count == Windows.upward.count else {
                break
            }
            let role = v[0] as? String ?? ""
            let value = Controls.shownValue(role: role, subrole: v[5] as? String ?? "", value: text(v[3]))
            path.append([role, [v[1], v[2]].compactMap { $0 as? String }.first { !$0.isEmpty } ?? value])
            let parent = v[4] as CFTypeRef
            at = role == kAXWindowRole || CFGetTypeID(parent) != AXUIElementGetTypeID() ? nil : (parent as! AXUIElement)
        }
        return path
    }

    private static let framing: [String] = [kAXRoleAttribute, kAXPositionAttribute, kAXSizeAttribute,
                                            kAXParentAttribute]

    /// What says something within reach of a point on `screen`, the display in use (in points): [{"role", "label",
    /// "value", "frame"}], the label being the title, else the description, read as Nearby.read reads (breadth first,
    /// what shows on the screen, at most ask.limit elements and for at most ask.budget seconds). Read under the
    /// smallest element at the point that holds the whole reach (its window or web page at most); when the reach holds
    /// the whole screen, under what the app in front shows (Nearby.front: its open menus and popovers first, then its
    /// focused window, read whole, its web page with it).
    func near(_ ask: NearAsk, on screen: CGRect) -> Nearby {
        let start = monotonic()
        guard let area = ask.area(on: screen) else {
            return Nearby()
        }
        let roots = (ask.whole(screen) ? front(on: screen) : nil).flatMap { $0.isEmpty ? nil : $0 }
            ?? holder(of: area, at: ask.x, ask.y).map { [$0] } ?? []
        return Nearby.read(from: roots, in: area, screen: screen, limit: ask.limit, budget: ask.budget,
                           start: start) { seen($0) }
    }

    /// An element as Nearby reads it: its role, label, value and frame, whether it is selected, what it holds.
    private func seen(_ el: AXUIElement) -> Nearby.Element<AXUIElement>? {
        var values: CFArray?
        guard AXUIElementCopyMultipleAttributeValues(timed(el), Windows.wanted as CFArray,
                                                     AXCopyMultipleAttributeOptions(), &values) == .success,
              let v = values as? [Any], v.count == Windows.wanted.count else {
            return nil
        }
        let role = v[0] as? String ?? "", subrole = v[8] as? String ?? ""
        return Nearby.Element(role: role, label: Controls.place(subrole: subrole) ? "" : labelOf(v),
                              value: Controls.shownValue(role: role, subrole: subrole, value: text(v[3])),
                              frame: frameOf(v), selected: (v[6] as? Bool) ?? false,
                              children: v[7] as? [AXUIElement] ?? [])
    }

    private static let holding: [String] = [kAXMenuBarAttribute, kAXChildrenAttribute, kAXWindowsAttribute]

    /// Where a reading of the whole front window starts (Nearby.front), in the app with the keyboard focus: its open
    /// menus and popovers, then its focused window when some of it shows on `screen`. Nil when no app has the focus,
    /// or this one has.
    private func front(on screen: CGRect) -> [AXUIElement]? {
        guard let app = focusedApp(), app.pid != ProcessInfo.processInfo.processIdentifier else {
            return nil
        }
        let el = timed(AXUIElementCreateApplication(app.pid))
        var values: CFArray?
        var held: [AXUIElement] = []
        if AXUIElementCopyMultipleAttributeValues(el, Windows.holding as CFArray, AXCopyMultipleAttributeOptions(),
                                                  &values) == .success,
           let v = values as? [Any], v.count == Windows.holding.count {
            let bar = v[0] as CFTypeRef
            if CFGetTypeID(bar) == AXUIElementGetTypeID() {
                held.append(bar as! AXUIElement)
            }
            held += (v[1] as? [AXUIElement] ?? []) + (v[2] as? [AXUIElement] ?? [])
        }
        return Nearby.front(app: held, window: shownWindow(of: app.pid, on: screen), same: { CFEqual($0, $1) }) {
            seen($0)
        }
    }

    private static let placing: [String] = [kAXPositionAttribute, kAXSizeAttribute]

    /// The focused window of the app `pid`, when some of it shows on `screen`.
    private func shownWindow(of pid: pid_t, on screen: CGRect) -> AXUIElement? {
        guard let window = focusedWindowElement(pid) else {
            return nil
        }
        var values: CFArray?
        guard AXUIElementCopyMultipleAttributeValues(window, Windows.placing as CFArray, AXCopyMultipleAttributeOptions(),
                                                     &values) == .success,
              let v = values as? [Any], v.count == 2, let o = point(v[0]), let s = size(v[1]),
              overlap(CGRect(origin: o, size: s), screen) != nil else {
            return nil
        }
        return window
    }

    /// The smallest element at a point (in points) that holds the whole of `area`: its window or web page at most.
    private func holder(of area: CGRect, at x: Double, _ y: Double) -> AXUIElement? {
        var root = under(x, y)
        for _ in 0..<40 {
            var values: CFArray?
            guard let el = root.map(timed),
                  AXUIElementCopyMultipleAttributeValues(el, Windows.framing as CFArray, AXCopyMultipleAttributeOptions(),
                                                         &values) == .success,
                  let v = values as? [Any], v.count == Windows.framing.count else {
                break
            }
            let role = v[0] as? String ?? ""
            let parent = v[3] as CFTypeRef
            if role == kAXWindowRole || role == "AXWebArea" || CFGetTypeID(parent) != AXUIElementGetTypeID() {
                break
            }
            if let o = point(v[1]), let s = size(v[2]), CGRect(origin: o, size: s).contains(area) {
                break
            }
            root = (parent as! AXUIElement)
        }
        return root
    }

    /// The deepest element at a point of the screen. Our own windows are looked through: when the point hits one,
    /// the app of the frontmost other window there is asked. So is the conversation's page (`page`, where it shows),
    /// whose controls a process of WebKit's has: one of them is ours when its window is.
    private func under(_ x: Double, _ y: Double) -> AXUIElement? {
        let me = ProcessInfo.processInfo.processIdentifier
        let at = hit(AXUIElementCreateSystemWide(), x, y)
        var pid: pid_t = 0
        guard let el = at, AXUIElementGetPid(el, &pid) == .success,
              pid == me || (page?.contains(CGPoint(x: x, y: y)) == true && owner(windowOf: el) == me) else {
            return at
        }
        let other = list().first { w in
            guard let owner = w["pid"] as? Int, pid_t(owner) != me, let wx = w["x"] as? CGFloat,
                  let wy = w["y"] as? CGFloat, let ww = w["w"] as? CGFloat, let wh = w["h"] as? CGFloat else {
                return false
            }
            return CGRect(x: wx, y: wy, width: ww, height: wh).contains(CGPoint(x: x, y: y))
        }
        return (other?["pid"] as? Int).flatMap { hit(AXUIElementCreateApplication(pid_t($0)), x, y) }
    }

    /// The process that has an element's window (0: none known).
    private func owner(windowOf el: AXUIElement) -> pid_t {
        var value: CFTypeRef?
        var pid: pid_t = 0
        guard AXUIElementCopyAttributeValue(timed(el), kAXWindowAttribute as CFString, &value) == .success,
              let v = value, CFGetTypeID(v) == AXUIElementGetTypeID(),
              AXUIElementGetPid(v as! AXUIElement, &pid) == .success else {
            return 0
        }
        return pid
    }

    /// An element's label from its values read as Windows.wanted lists them: the title, else the description.
    private func labelOf(_ v: [Any]) -> String {
        (v[1] as? String).flatMap { $0.isEmpty ? nil : $0 } ?? v[2] as? String ?? ""
    }

    /// An element's frame from its values read as Windows.wanted lists them; nil when it has no extent.
    private func frameOf(_ v: [Any]) -> CGRect? {
        guard let o = point(v[4]), let s = size(v[5]), s.width > 0, s.height > 0 else {
            return nil
        }
        return CGRect(origin: o, size: s)
    }

    /// The deepest element at a point under `root` (the whole screen, or one app).
    private func hit(_ root: AXUIElement, _ x: Double, _ y: Double) -> AXUIElement? {
        var el: AXUIElement?
        return AXUIElementCopyElementAtPosition(timed(root), Float(x), Float(y), &el) == .success ? el.map(timed) : nil
    }

    private func text(_ v: Any) -> String {
        if let s = v as? String {
            return String(s.prefix(200))
        }
        if let n = v as? NSNumber {
            return n.stringValue
        }
        return ""
    }

    private func point(_ v: Any) -> CGPoint? {
        guard CFGetTypeID(v as CFTypeRef) == AXValueGetTypeID() else {
            return nil
        }
        var p = CGPoint.zero
        return AXValueGetValue(v as! AXValue, .cgPoint, &p) ? p : nil
    }

    private func size(_ v: Any) -> CGSize? {
        guard CFGetTypeID(v as CFTypeRef) == AXValueGetTypeID() else {
            return nil
        }
        var s = CGSize.zero
        return AXValueGetValue(v as! AXValue, .cgSize, &s) ? s : nil
    }

    /// The control a ref of the readings names, while it is known (Refs); stale otherwise.
    private func element(_ ref: String) throws -> AXUIElement {
        guard let el = named.node(ref) else {
            throw Controls.stale(ref)
        }
        return timed(el)
    }

    /// Where a click reaches the control `ref` names, as it is now: the middle of its part on the screen, when what is
    /// there (this app's windows looked through) is the control or inside it; nil when a click there lands on
    /// something else (the control is covered, scrolled away or off the screen).
    func reach(_ ref: String) throws -> CGPoint? {
        let el = try element(ref)
        var values: CFArray?
        guard AXUIElementCopyMultipleAttributeValues(el, Windows.placing as CFArray, AXCopyMultipleAttributeOptions(),
                                                     &values) == .success,
              let v = values as? [Any], v.count == 2, let o = point(v[0]), let s = size(v[1]),
              let shown = overlap(CGRect(origin: o, size: s), Windows.desktop) else {
            return nil
        }
        var at = under(shown.midX, shown.midY)
        for _ in 0..<40 {
            guard let hit = at else {
                return nil
            }
            if CFEqual(hit, el) {
                return CGPoint(x: shown.midX, y: shown.midY)
            }
            var parent: CFTypeRef?
            guard AXUIElementCopyAttributeValue(hit, kAXParentAttribute as CFString, &parent) == .success,
                  let p = parent, CFGetTypeID(p) == AXUIElementGetTypeID() else {
                return nil
            }
            at = timed(p as! AXUIElement)
        }
        return nil
    }

    /// The control `ref` names takes the keyboard; whether it did.
    func focus(_ ref: String) throws -> Bool {
        AXUIElementSetAttributeValue(try element(ref), kAXFocusedAttribute as CFString, kCFBooleanTrue) == .success
    }

    func press(_ ref: String) throws {
        let status = AXUIElementPerformAction(try element(ref), kAXPressAction as CFString)
        guard status == .success else {
            throw AgentError.unable("pressing \(ref) failed (\(status.rawValue))")
        }
    }

    func select(_ ref: String) throws {
        let el = try element(ref)
        if AXUIElementSetAttributeValue(el, kAXSelectedAttribute as CFString, kCFBooleanTrue) != .success {
            try press(ref)
        }
    }

    func setValue(_ ref: String, _ value: String) throws {
        let status = AXUIElementSetAttributeValue(try element(ref), kAXValueAttribute as CFString, value as CFString)
        guard status == .success else {
            throw AgentError.unable("setting the value of \(ref) failed (\(status.rawValue))")
        }
    }

    // -------------------------------------------------------------------------------------------------- apps

    static func appURL(_ name: String) throws -> URL {
        if let u = NSWorkspace.shared.urlForApplication(withBundleIdentifier: name) {
            return u
        }
        if let running = NSWorkspace.shared.runningApplications.first(where: { $0.localizedName == name }),
           let u = running.bundleURL {
            return u
        }
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let paths = ["/Applications", "/System/Applications", "/System/Applications/Utilities", "/Applications/Utilities",
                     "/System/Library/CoreServices", home + "/Applications"].flatMap { dir in
            ((try? FileManager.default.contentsOfDirectory(atPath: dir)) ?? []).filter { $0.hasSuffix(".app") }
                .sorted().map { dir + "/" + $0 }
        }
        switch AppName.pick(name, among: paths.map { [($0 as NSString).lastPathComponent, MacDesktop.shownName($0)] }) {
        case .one(let at):
            return URL(fileURLWithPath: paths[at])
        case .several(let fits):
            throw AgentError.unable("several apps are named so: " + fits.map { MacDesktop.shownName(paths[$0]) }
                .joined(separator: ", "))
        case .none:
            throw AgentError.unable("no app named \(name)")
        }
    }

    /// Bring forward the window a click at `point` would land in, where it is an app's window behind the one in front:
    /// a click on a window behind brings it forward and goes no further in many apps (Chrome's pages among them), and
    /// would be lost (a run of 12-25: Gmail on a Google page behind Finder came forward and did not open). Nothing
    /// where the first thing at the point, front to back, is the window in front, a menu, a popover or anything else
    /// above the apps' windows, or one of this agent's own. True where that window is in front within `within` s; the
    /// click goes either way. A window that is the front app's first one on the screen is in front, read from the
    /// window list alone: Accessibility is asked only for one behind, as an app busy drawing (a web page's editor after
    /// each click of a run of them) answers it late or not at all, and each click waited the most for it (12-27).
    @discardableResult
    func bringForward(at point: CGPoint, within: Double = 0.5) -> Bool {
        let me = Int(ProcessInfo.processInfo.processIdentifier)
        guard let hit = onScreen().first(where: { w, _, box in
            box.contains(point) && (w[kCGWindowOwnerPID as String] as? Int) != me
        }), hit.level == 0, let number = hit.window[kCGWindowNumber as String] as? Int,
              let owner = hit.window[kCGWindowOwnerPID as String] as? Int else {
            return false
        }
        if Int(NSWorkspace.shared.frontmostApplication?.processIdentifier ?? -1) == owner,
           let first = onScreen().first(where: { w, level, _ in
               level == 0 && (w[kCGWindowOwnerPID as String] as? Int) == owner
           }), first.window[kCGWindowNumber as String] as? Int == number {
            return true
        }
        let id = Windows.hex(CGWindowID(number))
        if focus().window == id {
            return true
        }
        let pid = pid_t(owner)
        NSRunningApplication(processIdentifier: pid)?.activate()
        let app = timed(AXUIElementCreateApplication(pid))
        AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        var value: CFTypeRef?
        if AXUIElementCopyAttributeValue(app, kAXWindowsAttribute as CFString, &value) == .success,
           let windows = value as? [AXUIElement] {
            for w in windows.map(timed) {
                var wid: CGWindowID = 0
                if _AXUIElementGetWindow(w, &wid) == .success && wid == CGWindowID(number) {
                    AXUIElementPerformAction(w, kAXRaiseAction as CFString)
                    AXUIElementSetAttributeValue(w, kAXMainAttribute as CFString, kCFBooleanTrue)
                    break
                }
            }
        }
        let until = monotonic() + within
        while monotonic() < until {
            if focus().window == id {
                return true
            }
            Thread.sleep(forTimeInterval: 0.02)
        }
        return false
    }

    /// Bring an app to the front, opening it if it is not running, as clicking its Dock icon does.
    func activate(_ name: String) throws {
        let url = try Windows.appURL(name)
        try wait { done in
            let config = NSWorkspace.OpenConfiguration()
            config.activates = true
            NSWorkspace.shared.openApplication(at: url, configuration: config) { _, error in done(error) }
        }
        // Cooperative activation may leave it behind; the Accessibility API brings it forward then.
        let bundle = Bundle(url: url)?.bundleIdentifier ?? ""
        if let app = NSRunningApplication.runningApplications(withBundleIdentifier: bundle).first, !app.isActive {
            AXUIElementSetAttributeValue(timed(AXUIElementCreateApplication(app.processIdentifier)),
                                         kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        }
    }

    /// Open a file with the named app.
    func open(_ path: String, with name: String) throws {
        let app = try Windows.appURL(name)
        let file = URL(fileURLWithPath: (path as NSString).expandingTildeInPath)
        guard FileManager.default.fileExists(atPath: file.path) else {
            throw AgentError.unable("no file at \(path)")
        }
        try wait { done in
            let config = NSWorkspace.OpenConfiguration()
            config.activates = true
            NSWorkspace.shared.open([file], withApplicationAt: app, configuration: config) { _, error in done(error) }
        }
    }

    /// Start something that answers through a callback and wait for it (at most 10 s).
    private func wait(_ start: (@escaping (Error?) -> Void) -> Void) throws {
        let sem = DispatchSemaphore(value: 0)
        let box = ErrorBox()
        start { error in
            box.error = error
            sem.signal()
        }
        guard sem.wait(timeout: .now() + 10) == .success else {
            throw AgentError.unable("no answer in 10 s")
        }
        if let e = box.error {
            throw AgentError.unable("\(e.localizedDescription)")
        }
    }
}

private final class ErrorBox: @unchecked Sendable {
    var error: Error?
}
#endif
