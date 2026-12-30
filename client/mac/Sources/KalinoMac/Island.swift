#if os(macOS)
import AppKit
import Foundation
import KalinoCore
import WebKit

/// The island: the shared page as #island in a small window at the top of the screen, docked at the notch or where it
/// is dragged; it takes what the window's page takes, plus the microphone's loudness.
final class Island: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
    private static let kept = "island"               // defaults: island.docked, island.screen, island.dx, island.dy
    static let snap: CGFloat = 40                    // points from a screen's top where a drop docks it
    private let folder: URL
    private let page: URL
    private var script: String                       // the host's, with the user's language and lines
    var passOn: ((Bridge.Route) -> Void)?            // events other than fit and drag
    let panel = IslandPanel(contentRect: NSRect(x: 0, y: 0, width: 1, height: 1),
                            styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    private var web: PageView?
    private var log = ShowLog()
    private var size = NSSize.zero                   // as the page draws it
    private var docked = true
    private var at = NSPoint.zero                    // top middle, global points
    private var dragging: Any?
    private var hearing = false
    private var level = 0.0                          // last sent
    private var lies = ""                            // last sent
    private var pulse: Timer?
    private var pointerIn = false
    private var put: Put?                            // where it was put, kept across screens coming and going

    init(folder: URL, page: URL, script: String) {
        self.folder = folder
        self.page = page
        self.script = script
        super.init()
        let defaults = UserDefaults.standard
        docked = defaults.object(forKey: Island.kept + ".docked") as? Bool ?? true
        if let screen = defaults.object(forKey: Island.kept + ".screen") as? Int {
            put = Put(screen: UInt32(truncatingIfNeeded: screen), dx: defaults.double(forKey: Island.kept + ".dx"),
                      dy: defaults.double(forKey: Island.kept + ".dy"), docked: docked)
        }
        restore()
    }

    /// Its web view, loaded once `rules` keep it offline; on the main thread.
    func setUp(rules: WKContentRuleList?) {
        let web = WebPanel.pageView(script: script, handler: self)
        web.navigationDelegate = self
        web.autoresizingMask = [.width, .height]
        if let rules {
            web.configuration.userContentController.add(rules)
        }
        self.web = web
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.level = .statusBar                         // over the menu bar
        panel.hidesOnDeactivate = false
        panel.isReleasedWhenClosed = false
        panel.collectionBehavior = [.canJoinAllSpaces, .stationary, .fullScreenAuxiliary, .ignoresCycle]
        panel.sharingType = .none
        panel.contentView = web
        NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification,
                                               object: nil, queue: .main) { [weak self] _ in
            self?.restore()
            self?.place()
        }
        load()
        size = NSSize(width: 48, height: 32)             // shown at once: WebKit lays out no page in a hidden window
        place()
        let watch = Timer(timeInterval: 0.2, repeats: true) { [weak self] _ in self?.watchPointer() }
        watch.tolerance = 0.1                            // the system may wake for it with other work
        RunLoop.main.add(watch, forMode: .common)
    }

    /// Whether the pointer is on the island, told to the page as it changes: WebKit tells it no leaving in a window
    /// without the keyboard. Edges count: a pointer pushed up into the notch rests on the screen's top edge.
    private func watchPointer() {
        if dragging != nil && NSEvent.pressedMouseButtons & 1 == 0 {
            dropped()                                    // its button came up where this app heard nothing of it
        }
        let (p, f) = (NSEvent.mouseLocation, panel.frame)
        let inside = panel.isVisible && p.x >= f.minX && p.x <= f.maxX && p.y >= f.minY && p.y <= f.maxY
        guard inside != pointerIn, dragging == nil else {
            return
        }
        pointerIn = inside
        take(["host": ["over": inside]])
    }

    /// The page again in another language; on the main thread.
    func relanguage(script: String) {
        self.script = script
        guard let scripts = web?.configuration.userContentController else {
            return
        }
        scripts.removeAllUserScripts()
        scripts.addUserScript(WKUserScript(source: script, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        load()
    }

    /// A message for the page; whether the user is heard starts or stops the loudness. On the main thread.
    func take(_ message: [String: Any]) {
        if let heard = (message["host"] as? [String: Any])?["listening"] as? Bool, heard != hearing {
            hearing = heard
            listening()
        }
        if let script = log.take(message) {
            run(script)
        }
    }

    // --------------------------------------------------------------------------------------------- where it is

    /// The screen of a point, else the nearest.
    private static func screen(at p: NSPoint) -> NSScreen? {
        NSScreen.screens.first { $0.frame.insetBy(dx: -1, dy: -1).contains(p) }
            ?? NSScreen.screens.min { distance($0.frame, p) < distance($1.frame, p) }
    }

    private static func distance(_ r: NSRect, _ p: NSPoint) -> CGFloat {
        hypot(max(r.minX - p.x, 0, p.x - r.maxX), max(r.minY - p.y, 0, p.y - r.maxY))
    }

    /// A screen's notch size in points; zero without one.
    static func notch(of s: NSScreen) -> NSSize {
        guard s.safeAreaInsets.top > 0, let left = s.auxiliaryTopLeftArea, let right = s.auxiliaryTopRightArea else {
            return .zero
        }
        return NSSize(width: max(0, s.frame.width - left.width - right.width), height: s.safeAreaInsets.top)
    }

    /// Where it docks: the middle of the notch, or of the top edge.
    private static func dock(on s: NSScreen) -> NSPoint {
        let n = notch(of: s)
        let middle = n.width > 0 ? s.frame.minX + (s.auxiliaryTopLeftArea?.width ?? 0) + n.width / 2 : s.frame.midX
        return NSPoint(x: middle, y: s.frame.maxY)
    }

    /// The screen it docks on first: the notched one, else the main one.
    private static var home: NSScreen? {
        NSScreen.screens.first { notch(of: $0).width > 0 } ?? NSScreen.screens.first
    }

    /// Puts the window where the island is, at the page's size, and tells the page how it lies.
    private func place() {
        guard size.width > 0, let screen = at == .zero ? Island.home : Island.screen(at: at) else {
            return
        }
        if docked {
            at = Island.dock(on: screen)
        } else {
            let f = screen.frame
            at.x = min(max(at.x, f.minX + size.width / 2), f.maxX - size.width / 2)
            at.y = min(max(at.y, f.minY + size.height), f.maxY)
        }
        panel.setFrame(NSRect(x: (at.x - size.width / 2).rounded(), y: (at.y - size.height).rounded(),
                              width: size.width, height: size.height), display: true)
        let n = docked ? Island.notch(of: screen) : .zero
        let now: [String: Any] = ["host": ["island": ["docked": docked, "notch": [n.width, n.height]]]]
        if let text = Bridge.json(now), text != lies {
            lies = text
            take(now)
        }
        if !panel.isVisible {
            panel.orderFrontRegardless()
        }
    }

    /// Remembers where it is now (after place: docked, its place on the notch): its screen and its top middle from
    /// that screen's top left, which stay the same as screens come and go and the desktop's origin moves.
    private func keep() {
        guard let s = Island.screen(at: at), let id = Island.number(of: s) else {
            return
        }
        put = Put(screen: id, dx: at.x - s.frame.minX, dy: s.frame.maxY - at.y, docked: docked)
        let defaults = UserDefaults.standard
        defaults.set(docked, forKey: Island.kept + ".docked")
        defaults.set(Int(id), forKey: Island.kept + ".screen")
        defaults.set(at.x - s.frame.minX, forKey: Island.kept + ".dx")
        defaults.set(s.frame.maxY - at.y, forKey: Island.kept + ".dy")
    }

    /// Back where it was put while its screen is connected; meanwhile docked on the home screen, its place kept.
    private func restore() {
        guard let put else {
            return
        }
        if let s = NSScreen.screens.first(where: { Island.number(of: $0) == put.screen }) {
            at = NSPoint(x: s.frame.minX + put.dx, y: s.frame.maxY - put.dy)
            docked = put.docked
        } else {
            at = .zero
            docked = true
        }
    }

    /// The system's number for a screen, the same while it stays connected.
    private static func number(of s: NSScreen) -> UInt32? {
        (s.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value
    }

    /// Its top middle at `top` (points from the main display's top left), docked when that is near a screen's top: as
    /// Kalino's own move_island asks; on the main thread.
    func move(to top: (x: Double, y: Double)) {
        at = NSPoint(x: top.x, y: (NSScreen.screens.first?.frame.height ?? 0) - top.y)
        docked = Island.screen(at: at).map { at.y >= $0.frame.maxY - Island.snap } ?? false
        place()
        keep()
    }

    /// Follows the pointer until the button comes up; let go near a screen's top it docks.
    private func drag() {
        guard dragging == nil, NSEvent.pressedMouseButtons & 1 != 0 else {
            return
        }
        let (from, start) = (NSEvent.mouseLocation, panel.frame)
        docked = false
        at = NSPoint(x: start.midX, y: start.maxY)
        place()
        dragging = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDragged, .leftMouseUp]) { [weak self] e in
            guard let self else {
                return e
            }
            let now = NSEvent.mouseLocation
            at = NSPoint(x: start.midX + now.x - from.x, y: start.maxY + now.y - from.y)
            if e.type == .leftMouseUp {
                dropped()
                return e
            }
            place()
            return e
        }
    }

    /// The drag is over: let go near a screen's top it docks; kept where it is.
    private func dropped() {
        if let d = dragging {
            NSEvent.removeMonitor(d)
        }
        dragging = nil
        if let s = Island.screen(at: at), at.y >= s.frame.maxY - Island.snap {
            docked = true
        }
        place()
        keep()
    }

    // --------------------------------------------------------------------------------------------- the loudness

    /// Sends the loudness ten times a second while the user is heard, when it changes.
    private func listening() {
        pulse?.invalidate()
        pulse = nil
        guard hearing else {
            return
        }
        let timer = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in
            guard let self else {
                return
            }
            let now = ((Loudness.shared.recent.last ?? 0) * 100).rounded() / 100
            if abs(now - level) >= 0.03 || (now == 0 && level != 0) {
                level = now
                if log.loaded, let script = Bridge.json(["host": ["level": now]]).flatMap({ Bridge.showing([$0]) }) {
                    run(script)
                }
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        pulse = timer
    }

    // --------------------------------------------------------------------------------------------- the page

    private func load() {
        log.unload()
        var at = URLComponents(url: page, resolvingAgainstBaseURL: false)
        at?.fragment = "island"
        web?.loadFileURL(at?.url ?? page, allowingReadAccessTo: folder)
    }

    private func run(_ script: String) {
        web?.evaluateJavaScript(script) { _, error in
            if let error {
                print("the island's page did not take a message: \(error.localizedDescription)")
            }
        }
    }

    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        decisionHandler(WebPanel.policy(for: navigationAction, folder: folder))
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        log.unload()
        level = 0
    }

    /// Loaded: the page gets what was kept and how the island lies.
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if let script = log.load() {
            run(script)
        }
        place()
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        load()
    }

    /// Fit and drag are handled here; the rest is passed on.
    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, message.frameInfo.request.url?.isFileURL == true else {
            return
        }
        let route = Bridge.route(message.body)
        switch route {
        case .host(.fit, let event):
            let w = Wire.number(event["width"]) ?? 0, h = Wire.number(event["height"]) ?? 0
            if w > 0, h > 0 {
                size = NSSize(width: w, height: h)
                place()
            }
        case .host(.drag, _):
            drag()
        default:
            passOn?(route)
        }
    }
}

/// The island's window, which never takes the keyboard.
final class IslandPanel: NSPanel {
    override var canBecomeKey: Bool {
        false
    }
}

/// Where the island was put: its screen, its top middle from that screen's top left, and whether it docks there.
private struct Put {
    var screen: UInt32
    var dx: CGFloat
    var dy: CGFloat
    var docked: Bool
}
#endif
