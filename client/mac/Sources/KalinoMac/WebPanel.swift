#if os(macOS)
import AppKit
import Foundation
import KalinoCore
import WebKit

/// The conversation and the settings in a window, drawn by the page every platform shares (client/ui's built files, in
/// the folder Bridge.folder names) in a web view: the agent's one window, in a session started in a terminal and in the
/// app alike. It holds the page to its own files: nothing on the network loads in it, a link the user clicks opens in
/// the browser, and a file dropped on it does not replace it. Two sizes, the page switching between them (layout): the
/// panel, docked at the right of the main screen, which it opens as each time (as the page does); and a large window to
/// move and resize. Each keeps its place and size from one start to the next. As every window of this app, it never
/// takes the keyboard by itself (only a click in it does: KeylessPanel), and the agent's own picture leaves it out; the
/// agent's pointer goes through it while the agent acts (standAside), until the user's comes back onto it (handBack).
/// The island is shown by default; the menu bar, its shortcut (Shortcut.conversation, from any app) and the island show
/// and hide the window.
///
/// What passes between the page and the agent is protocol/'s, through window.kalino (Bridge): the core's messages go
/// to the page as they are, in order, kept until the page has loaded and for a page that loads again (ShowLog); the
/// page's events come back here, a host event done by the app (hiding the window and its size here, the rest by
/// `app`), any other put in the inbox for the core.
final class WebPanel: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
    /// The two sizes, by the names the page asks for them with (protocol/schema.json, layout).
    enum Size: String {
        case panel, window
    }

    static let width: CGFloat = 360                  // the docked panel's
    private static let kept = "webPanel"             // the user's defaults: webPanel.panel, webPanel.window (frames)
    private let folder: URL
    private let page: URL
    private let script: String                       // the host's file (Bridge.hostFile), which makes window.kalino
    var inbox: Inbox?                                // where the page's events for the core go
    var app: ((HostEvent, [String: Any]) -> Void)?   // a host event the app does, and the event; on the main thread
    let place = Place()                              // where it shows, for the reading of the controls at a point
    var standing: (() -> [String: Any])?             // how the app stands now (Bridge.standing), for the page
    private var told = ""                            // what the page was told of it last
    private var looking: Timer?                      // while a permission is missing: how it stands looked at again
    private var web: PageView?
    private var panels: [Size: KeylessPanel] = [:]
    private var size = Size.panel
    private var log = ShowLog()
    private var dragging: Any?                       // the pointer's moves followed while the window is dragged
    private let asideLock = NSLock()
    private var aside = false                        // its windows let the agent's pointer through (standAside)
    private var relanguaged = false                  // loading again in another language, from the settings
    private var key: HotKey?                         // Shortcut.conversation from any app; nil if another app holds it
    let island: Island

    private init(folder: URL, page: URL, script: String) {
        self.folder = folder
        self.page = page
        self.script = script
        island = Island(folder: folder, page: page,
                        script: Bridge.host(script: script, lang: Lang.code, texts: Lang.shared.texts(in: Lang.code)))
    }

    /// The window, when its page is there with the host's file beside it (Bridge.hostFile); nil otherwise, the agent
    /// saying so on its output and going on without one.
    static func made(_ env: [String: String] = ProcessInfo.processInfo.environment) -> WebPanel? {
        let program = Bundle.main.executablePath ?? CommandLine.arguments[0]
        let folder = URL(fileURLWithPath: Bridge.folder(env: env, program: program), isDirectory: true)
        let page = folder.appendingPathComponent("index.html")
        guard FileManager.default.fileExists(atPath: page.path),
              let script = try? String(contentsOf: folder.appendingPathComponent(Bridge.hostFile), encoding: .utf8)
        else {
            WebPanel.tell("The window's page is not whole in \(folder.path), index.html and \(Bridge.hostFile) "
                          + "(KALINO_UI names its folder): no conversation window")
            return nil
        }
        return WebPanel(folder: folder, page: page, script: script)
    }

    /// The web view in the panel, and the page loading in it once the rules that keep it off the network are in; on the
    /// main thread.
    func setUp() {
        key = HotKey(.conversation) { [weak self] in self?.toggle() }
        let apps = UserShortcuts.apps()
        DispatchQueue.global().async { [weak self] in       // keys another app's menu or the system has stay theirs
            if UserShortcuts.user(of: Shortcut.conversation.clash, apps: apps) != nil {
                DispatchQueue.main.async { self?.key = nil }
            }
        }
        let web = WebPanel.pageView(script: Bridge.host(script: script, lang: Lang.code,
                                                        texts: Lang.shared.texts(in: Lang.code)), handler: self)
        web.navigationDelegate = self
        web.autoresizingMask = [.width, .height]
        self.web = web
        for s in [Size.panel, .window] {
            panels[s] = made(s)
        }
        put()
        island.passOn = { [weak self] route in
            switch route {
            case .host(.unfold, _):
                self?.show(true)
            case .host(let kind, let event):
                self?.app?(kind, event)
            case .inbox(let event):
                self?.inbox?.post(event)
            case .dropped:
                break
            }
        }
        WebPanel.offline { [weak self] rules in
            if let rules {
                web.configuration.userContentController.add(rules)
            }
            self?.load()
            self?.island.setUp(rules: rules)
        }
    }

    /// A web view for the page (the window's or the island's), with window.kalino made by `script`.
    static func pageView(script: String, handler: WKScriptMessageHandler) -> PageView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.userContentController.addUserScript(WKUserScript(source: script, injectionTime: .atDocumentStart,
                                                                forMainFrameOnly: true))
        config.userContentController.add(handler, name: Bridge.handler)
        let web = PageView(frame: .zero, configuration: config)
        setting(web, "drawsBackground", false)
        return web
    }

    /// The page loaded again in the language now (Lang.use): its lines are the host's, given as it loads. What the
    /// core showed is given to it again as it loads (ShowLog). On the main thread.
    func relanguage() {
        guard let web else {
            return
        }
        let scripts = web.configuration.userContentController
        scripts.removeAllUserScripts()
        relanguaged = true
        let host = Bridge.host(script: script, lang: Lang.code, texts: Lang.shared.texts(in: Lang.code))
        scripts.addUserScript(WKUserScript(source: host, injectionTime: .atDocumentStart, forMainFrameOnly: true))
        load()
        island.relanguage(script: host)
    }

    /// Its windows, one of them shown at a time.
    var windows: [NSWindow] {
        Array(panels.values)
    }

    /// The keys that show and hide it from any app, if it has them (another app may hold them).
    var shortcut: Shortcut? {
        key == nil ? nil : .conversation
    }

    /// Whether it shows.
    var shown: Bool {
        windows.contains { $0.isVisible }
    }

    /// The keys the user types go to it: a click in it gave it the keyboard.
    var typedIn: Bool {
        windows.contains { $0.isKeyWindow }
    }

    func toggle() {
        show(!shown)
    }

    /// The agent's own pointer goes through the window from now until the user's pointer comes back onto it. It is
    /// left out of the model's picture, so a click the model aims at what lies under it must land there (a Gmail draft
    /// docked at the bottom right took none of the model's clicks while the panel sat on it). Any thread but the main
    /// one; waits at most a fifth of a second for the main thread to make it so, and not at all while it stands aside
    /// already (the clicks of a run after the first).
    func standAside() {
        guard !asideLock.withLock({ aside }) else {
            return
        }
        let done = DispatchSemaphore(value: 0)
        DispatchQueue.main.async { [self] in
            for w in windows + [island.panel] {
                w.ignoresMouseEvents = true
            }
            asideLock.withLock { aside = true }
            done.signal()
        }
        _ = done.wait(timeout: .now() + 0.2)
    }

    /// The user's pointer is on the window: it takes the user's clicks, drags and scrolls again; on the main thread.
    func handBack() {
        asideLock.withLock { aside = false }
        for w in windows + [island.panel] where w.ignoresMouseEvents {
            w.ignoresMouseEvents = false
        }
    }

    /// Whether a point in event coordinates (from the top left of the main screen) is on the window: the user moving or
    /// scrolling it is not the user's hand on what the agent is doing.
    func contains(_ p: CGPoint) -> Bool {
        guard let screen = NSScreen.screens.first else {
            return false
        }
        let at = NSPoint(x: p.x, y: screen.frame.height - p.y)
        return (windows + [island.panel]).contains { $0.isVisible && $0.frame.contains(at) }
    }

    private var panel: KeylessPanel? {
        panels[size]
    }

    /// Show it (out of the Dock, minimized) or hide it.
    func show(_ on: Bool) {
        guard let panel else {
            return
        }
        if on, panel.isMiniaturized {
            panel.deminiaturize(nil)
        } else if panel.isVisible != on {
            if on {
                panel.orderFrontRegardless()
            } else {
                panel.orderOut(nil)
            }
        }
        noteThePlace()
    }

    /// Into the Dock, as a Mac's window minimizes; the Dock, the menu bar and the shortcut show it again. While it shows
    /// it stays in front of the other apps' windows.
    func minimize() {
        panel?.miniaturize(nil)
    }

    /// The window moved with the pointer from the press on its head the page saw until the button comes up (drag):
    /// one docked at the side of the screen has no title bar to move it by. On the main thread.
    func drag() {
        if let d = dragging, NSEvent.pressedMouseButtons & 1 == 0 {
            NSEvent.removeMonitor(d)                     // a drag whose button came up where this app heard nothing
            dragging = nil
        }
        guard let p = panel, dragging == nil, NSEvent.pressedMouseButtons & 1 != 0 else {
            return
        }
        let (from, origin) = (NSEvent.mouseLocation, p.frame.origin)
        dragging = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDragged, .leftMouseUp]) { [weak self, weak p] e in
            if e.type == .leftMouseUp {
                if let d = self?.dragging {
                    NSEvent.removeMonitor(d)
                }
                self?.dragging = nil
            } else if let p {
                let now = NSEvent.mouseLocation
                p.setFrameOrigin(NSPoint(x: origin.x + now.x - from.x, y: origin.y + now.y - from.y))
            }
            return e
        }
    }

    /// This size in place of the one there, shown.
    func lay(_ size: Size) {
        swap(to: size)
        show(true)
    }

    /// The page into the window of this size, shown where the other one was. The large one grows out of the panel
    /// docked at the side: from the panel's place to its own size, its top right corner where the panel's was (kept
    /// on the screen), as a Mac's window zooms.
    private func swap(to size: Size) {
        guard size != self.size else {
            return
        }
        let showing = panel?.isVisible == true
        let from = panel?.frame
        panel?.orderOut(nil)
        self.size = size
        put()
        if showing, let p = panel {
            if size == .window, let from {
                let screen = (NSScreen.screens.first { $0.frame.intersects(from) } ?? NSScreen.main)?.visibleFrame
                    ?? from
                let w = min(p.frame.width, screen.width - 16), h = min(p.frame.height, screen.height - 16)
                var to = NSRect(x: from.maxX - w, y: from.maxY - h, width: w, height: h)
                to.origin.x = max(screen.minX + 8, min(to.origin.x, screen.maxX - w - 8))
                to.origin.y = max(screen.minY + 8, min(to.origin.y, screen.maxY - h - 8))
                p.setFrame(from, display: false)
                p.orderFrontRegardless()
                p.setFrame(to, display: true, animate: true)
            } else {
                p.orderFrontRegardless()
            }
        }
        noteThePlace()
    }

    /// The system's folder chooser for a folder setting (`name`), opened at the folder it has (`at`): on the large
    /// window as its sheet, else on its own above the panel. The folder chosen goes to the core as that setting
    /// (configure), which keeps it or says why not; nothing when the user cancels. On the main thread.
    private func chooseFolder(_ name: String, at: String) {
        let chooser = NSOpenPanel()
        chooser.canChooseFiles = false
        chooser.canChooseDirectories = true
        chooser.canCreateDirectories = true
        chooser.allowsMultipleSelection = false
        chooser.prompt = Lang.tr("Select Folder")
        if !at.isEmpty {
            chooser.directoryURL = URL(fileURLWithPath: at, isDirectory: true)
        }
        let chosen: (NSApplication.ModalResponse) -> Void = { [weak self, weak chooser] answer in
            if answer == .OK, let url = chooser?.url {
                self?.inbox?.post(Setting.configure(name, url.path))
            }
        }
        NSApp.activate()
        if let panel, panel.styleMask.contains(.titled), panel.isVisible {
            chooser.beginSheetModal(for: panel, completionHandler: chosen)
        } else {
            chooser.level = .modalPanel
            chooser.begin(completionHandler: chosen)
        }
    }

    /// The settings, from the menu: the window shown, and its page told to show them, after what the core has shown it
    /// so far (once it has loaded).
    func settings() {
        show(true)
        take(Bridge.view(.settings))
    }

    /// A line of the agent's own (which keys to press, Kalino.app put in place), in the conversation; on the main
    /// thread.
    func add(_ line: [String: Any]) {
        give(["chat": line])
    }

    /// Tell the page how the app stands (`standing`), when that has changed since it was last told; on the main
    /// thread. While a permission is missing it is looked at again every second, to see it given in System Settings.
    func tellStanding() {
        guard let now = standing?(), let text = Bridge.json(now) else {
            return
        }
        if text != told {
            told = text
            take(now)
        }
        let missing = ((now["host"] as? [String: Any])?["permissions"] as? [String: Any])?["missing"] as? [String] ?? []
        if missing.isEmpty {
            looking?.invalidate()
            looking = nil
        } else if looking == nil {
            let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in self?.tellStanding() }
            RunLoop.main.add(timer, forMode: .common)
            looking = timer
        }
    }

    /// A message from the core, or the app's own (Bridge.view), from any thread: it goes to the page as it is, in
    /// order, once the page has loaded, and to the island's.
    func take(_ message: [String: Any]) {
        DispatchQueue.main.async { [self] in
            give(message)
            island.take(message)
        }
    }

    /// A message to the page, kept for it until it has loaded; on the main thread.
    private func give(_ message: [String: Any]) {
        if let script = log.take(message) {
            run(script)
        }
    }

    private func run(_ script: String) {
        web?.evaluateJavaScript(script) { _, error in
            if let error {
                WebPanel.tell("the window's page did not take a message: \(error.localizedDescription)")
            }
        }
    }

    private func load() {
        log.unload()
        web?.loadFileURL(page, allowingReadAccessTo: folder)
    }

    /// The web view into the panel of this size.
    private func put() {
        guard let web, let holder = panel?.contentView else {
            return
        }
        web.removeFromSuperview()
        web.frame = holder.bounds
        holder.addSubview(web)
    }

    /// Where it shows now, for any thread: the panel's frame from the top left of the main screen, none while hidden.
    private func noteThePlace() {
        guard let panel, panel.isVisible, let screen = NSScreen.screens.first else {
            place.set(nil)
            return
        }
        let f = panel.frame
        place.set(CGRect(x: f.minX, y: screen.frame.height - f.maxY, width: f.width, height: f.height))
    }

    /// The window of a size, where it was last.
    private func made(_ size: Size) -> KeylessPanel {
        let docked = size == .panel
        let style: NSWindow.StyleMask = docked ? [.borderless, .nonactivatingPanel, .resizable, .miniaturizable]
            : [.titled, .closable, .miniaturizable, .resizable, .nonactivatingPanel]
        let p = KeylessPanel(contentRect: NSRect(x: 0, y: 0, width: WebPanel.width, height: 400), styleMask: style,
                             backing: .buffered, defer: false)
        p.setFrame(WebPanel.frame(size), display: false)
        p.title = "Kalino"
        p.appearance = NSAppearance(named: .aqua)    // light, as the page is, in dark mode too
        p.isFloatingPanel = true
        p.level = .floating
        p.becomesKeyOnlyIfNeeded = false             // a click on the page gives it the keyboard: its box takes words
        p.hidesOnDeactivate = false
        p.isReleasedWhenClosed = false               // its × hides it, to show again from the menu
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        p.sharingType = .none
        p.minSize = NSSize(width: 280, height: 240)
        let holder = NSView()
        holder.wantsLayer = true
        if docked {
            p.backgroundColor = .clear
            p.isOpaque = false
            p.hasShadow = true
            holder.layer?.cornerRadius = 12
            holder.layer?.masksToBounds = true
        }
        p.contentView = holder
        let center = NotificationCenter.default
        for name in [NSWindow.didMoveNotification, NSWindow.didResizeNotification] {
            center.addObserver(forName: name, object: p, queue: .main) { [weak self, weak p] _ in
                if let p {
                    UserDefaults.standard.set(NSStringFromRect(p.frame), forKey: WebPanel.kept + "." + size.rawValue)
                }
                self?.noteThePlace()
            }
        }
        center.addObserver(forName: NSWindow.willCloseNotification, object: p, queue: .main) { [weak self] _ in
            self?.place.set(nil)
        }
        // Minimized, its picture is the Dock's to draw: the agent's own pictures leave it out only while it shows.
        center.addObserver(forName: NSWindow.willMiniaturizeNotification, object: p, queue: .main) { [weak p] _ in
            p?.sharingType = .readOnly
        }
        for name in [NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification] {
            center.addObserver(forName: name, object: p, queue: .main) { [weak self, weak p] _ in
                if p?.isMiniaturized == false {
                    p?.sharingType = .none
                }
                self?.noteThePlace()
            }
        }
        return p
    }

    /// Where the window of a size was last, while that is still on a screen; else where it first opens: the panel at
    /// the right of the main screen, seven tenths of it high; the large window in its middle.
    private static func frame(_ size: Size) -> NSRect {
        if let last = UserDefaults.standard.string(forKey: kept + "." + size.rawValue).map(NSRectFromString),
           last.width >= 200, last.height >= 150, NSScreen.screens.contains(where: {
               let seen = $0.visibleFrame.intersection(last)
               return seen.width >= 100 && seen.height >= 60
           }) {
            return last
        }
        let v = NSScreen.screens.first?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 800)
        switch size {
        case .panel:
            return NSRect(x: v.maxX - width - 16, y: v.minY + v.height * 0.2, width: width, height: v.height * 0.7)
        case .window:
            let w = min(820, v.width - 80), h = min(720, v.height - 80)
            return NSRect(x: v.midX - w / 2, y: v.midY - h / 2, width: w, height: h)
        }
    }

    /// Every load the page asks for but of its own files and of what it makes itself (data, blob) blocked.
    private static let offlineRules = """
        [{"trigger": {"url-filter": ".*"}, "action": {"type": "block"}},
         {"trigger": {"url-filter": "^file:"}, "action": {"type": "ignore-previous-rules"}},
         {"trigger": {"url-filter": "^data:"}, "action": {"type": "ignore-previous-rules"}},
         {"trigger": {"url-filter": "^blob:"}, "action": {"type": "ignore-previous-rules"}}]
        """

    /// The rules that keep the page off the network, made in the temporary folder; nil, and said, when they cannot be
    /// (the page loads all the same: it asks for nothing on the network).
    static func offline(_ done: @escaping (WKContentRuleList?) -> Void) {
        let store = WKContentRuleListStore(url: FileManager.default.temporaryDirectory
            .appendingPathComponent("kalino-ui", isDirectory: true))
        store?.compileContentRuleList(forIdentifier: "offline", encodedContentRuleList: offlineRules) { rules, error in
            if let error {
                WebPanel.tell("the window's page cannot be kept off the network: \(error.localizedDescription)")
            }
            done(rules)
        }
    }

    /// A line on the agent's output, at once.
    private static func tell(_ line: String) {
        print(line)
        fflush(stdout)
    }

    /// A setting WebKit has under no public name, set where this WebKit has it, else said.
    private static func setting(_ object: NSObject, _ name: String, _ value: Bool) {
        let setter = "set" + name.prefix(1).uppercased() + name.dropFirst() + ":"
        guard [setter, "_" + setter].contains(where: { object.responds(to: NSSelectorFromString($0)) }) else {
            WebPanel.tell("this WebKit has no \(name)")
            return
        }
        object.setValue(value, forKey: name)
    }

    // ------------------------------------------------------------------------------------- the page's comings

    /// Only the page's own files load in it; a link the user clicks to a web page or a mail opens in its app.
    func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        decisionHandler(WebPanel.policy(for: navigationAction, folder: folder))
    }

    /// Only the page's own files load; a clicked web or mail link opens in its app.
    static func policy(for navigationAction: WKNavigationAction, folder: URL) -> WKNavigationActionPolicy {
        let url = navigationAction.request.url
        if let url, url.isFileURL,
           url.resolvingSymlinksInPath().path.hasPrefix(folder.resolvingSymlinksInPath().path + "/") {
            return .allow
        }
        if let url, navigationAction.navigationType == .linkActivated,
           ["https", "http", "mailto"].contains(url.scheme?.lowercased() ?? "") {
            NSWorkspace.shared.open(url)
        }
        return .cancel
    }

    /// The page loads (again: a reload, or its process ended): it starts in the panel, and so does the window.
    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        log.unload()
        swap(to: .panel)
    }

    /// The page has loaded: it is given every message kept, then each as it comes, and the size it is shown in; loaded
    /// again in another language, it shows the settings it was changed in.
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if let script = log.load() {
            run(script)
        }
        take(["host": ["layout": size.rawValue]])
        if relanguaged {
            relanguaged = false
            take(Bridge.view(.settings))
        }
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        WebPanel.tell("the window's page did not load: \(error.localizedDescription)")
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        WebPanel.tell("the window's page did not load: \(error.localizedDescription)")
    }

    /// The page's process ended (the system short of memory): the page loads again and is given what it had.
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        WebPanel.tell("the window's page stopped: loading it again")
        load()
    }

    /// What the page sends (window.kalino.send), from the page alone: a host event done here, any other event put in
    /// the inbox for the core.
    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.frameInfo.isMainFrame, message.frameInfo.request.url?.isFileURL == true else {
            return
        }
        switch Bridge.route(message.body) {
        case .host(.hide, _):
            show(false)
        case .host(.minimize, _):
            minimize()
        case .host(.folder, let event):
            if let name = event["name"] as? String {
                chooseFolder(name, at: event["at"] as? String ?? "")
            }
        case .host(.layout, let event):
            if let size = Size(rawValue: event["as"] as? String ?? "") {
                lay(size)
            } else if event["as"] as? String == "island" {
                show(false)
            }
        case .host(let kind, let event):
            app?(kind, event)
        case .inbox(let event):
            inbox?.post(event)
        case .dropped:
            WebPanel.tell("the window's page sent what is no event")
        }
    }
}

/// The web view the page is in. A click goes to the page at once, the first one on a window without the keyboard too
/// (the stop button stops at the first click), hover works, and the keys that copy, cut, paste, select all and undo
/// work in it, though the app has no menus of its own to give them.
final class PageView: WKWebView {
    private var moves: NSTrackingArea?
    private static let edits: [String: Selector] = [
        "c": #selector(NSText.copy(_:)), "x": #selector(NSText.cut(_:)), "v": #selector(NSText.paste(_:)),
        "a": #selector(NSText.selectAll(_:)), "z": Selector(("undo:")),
    ]

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        true
    }

    /// Hover works without the keyboard: WebKit tracks the pointer only in the key window.
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let moves {
            removeTrackingArea(moves)
        }
        var options: NSTrackingArea.Options = [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect]
        if let w = window, bounds.contains(convert(w.mouseLocationOutsideOfEventStream, from: nil)) {
            options.insert(.assumeInside)       // made under the pointer: its leaving is still told
        }
        let area = NSTrackingArea(rect: .zero, options: options, owner: self, userInfo: nil)
        addTrackingArea(area)
        moves = area
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if event.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command,
           let action = PageView.edits[event.charactersIgnoringModifiers?.lowercased() ?? ""],
           NSApp.sendAction(action, to: nil, from: self) {
            return true
        }
        return super.performKeyEquivalent(with: event)
    }
}

/// Where the window shows, for any thread: its frame in points from the top left of the main screen, none while it is
/// hidden. The reading of the controls at a point (Windows) looks through the page's, which a process of WebKit's draws
/// and so are not this app's own.
final class Place {
    private let lock = NSLock()
    private var frame: CGRect?

    func set(_ f: CGRect?) {
        lock.withLock { frame = f }
    }

    func contains(_ p: CGPoint) -> Bool {
        lock.withLock { frame?.contains(p) ?? false }
    }
}
#endif
