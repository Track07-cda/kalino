#if os(macOS)
import AppKit
import CoreGraphics
import Foundation
import KalinoCore

/// The Mac as the agent's desktop: ScreenCaptureKit's frames, CGEvent's input, the Accessibility API's focus and
/// controls, the overlay and the microphone. Coordinates are global points from the main display's top left (the
/// agent maps those of its API through the display in use); the picture is of one display, one pixel a point.
public final class MacDesktop: Desktop {
    private let capture = Capture()
    private let input = Input()
    private let windowsReader = Windows()
    private let overlay = Overlay()
    private let mic = Mic()
    private var watch: Watch?
    private var menuBar: MenuBar?
    private lazy var bar = Bar(windows: windowsReader)
    private var hiding: NSKeyValueObservation?         // an app in front hiding the menu bar, or showing it again
    private let chat = WebPanel.made()                 // the window, when its page is there
    private var runner: App.Runner?                    // the app's core, and the install from its package first

    /// The kinds that put the pointer somewhere on the screen.
    static let pointing: Set<String> = ["click", "move", "drag", "scroll", "mouse_down", "mouse_up", "seq"]
    /// The kinds that may name a control (its ref, from the list beside the last screenshot) in place of a point.
    static let onControls: Set<String> = ["click", "type"]

    public init() {
        windowsReader.page = chat?.place
    }

    public var redraws: Redraws? {
        capture.redraws
    }

    /// The active displays, each as one (a mirror of another is that one).
    public func displays() -> [Display] {
        var count: UInt32 = 0
        guard CGGetActiveDisplayList(0, nil, &count) == .success, count > 0 else {
            return []
        }
        var ids = [CGDirectDisplayID](repeating: 0, count: Int(count))
        guard CGGetActiveDisplayList(count, &ids, &count) == .success else {
            return []
        }
        return ids.prefix(Int(count)).filter { CGDisplayMirrorsDisplay($0) == kCGNullDirectDisplay }.map { id in
            let b = CGDisplayBounds(id)
            var scale = 1.0
            if let mode = CGDisplayCopyDisplayMode(id), mode.width > 0 {
                scale = Double(mode.pixelWidth) / Double(mode.width)
            }
            return Display(id: String(id), x: b.minX, y: b.minY, w: b.width, h: b.height, scale: scale,
                           main: id == CGMainDisplayID())
        }
    }

    /// The focused window, where it is listed (not one of this app's), else the frontmost window of another app.
    public func front() -> CGRect? {
        let me = Int(ProcessInfo.processInfo.processIdentifier)
        let theirs = windowsReader.list().filter { $0["pid"] as? Int != me }
        let focused = windowsReader.focus().window
        guard let w = theirs.first(where: { $0["id"] as? String == focused }) ?? theirs.first,
              let x = Wire.number(w["x"]), let y = Wire.number(w["y"]), let width = Wire.number(w["w"]),
              let height = Wire.number(w["h"]) else {
            return nil
        }
        return CGRect(x: x, y: y, width: width, height: height)
    }

    public func pointer() -> CGPoint? {
        Input.pointer()
    }

    public func grab(_ on: Display) throws -> Frame {
        renewBar()
        guard let id = CGDirectDisplayID(on.id) else {
            throw AgentError.unable("no display \(on.id)")
        }
        return try capture.grab(id)
    }

    /// Have the menu bar read again once the last reading is old, for the next status line in it and the next picture,
    /// which leaves the agent's own icon out: icons come and go with no word to us. Any thread; nothing waits for it.
    private func renewBar() {
        DispatchQueue.main.async { [weak self] in self?.bar.look(unless: Bar.good) }
    }

    public func perform(_ a: Action) throws {
        guard AXIsProcessTrusted() || ["activate_app", "open_with"].contains(a.kind) else {
            throw AgentError.unable("Accessibility is not allowed for this app, so it cannot click or type")
        }
        if MacDesktop.pointing.contains(a.kind) {
            chat?.standAside()                             // the window is not in the picture: nor in the way
        }
        if !a.target.isEmpty, MacDesktop.onControls.contains(a.kind) {
            return try onControl(a)                        // by the ref: its x and y are the core's, for its overlay
        }
        let at = a.point.map { CGPoint(x: $0.x, y: $0.y) }
        let hold = Keys.combo(a.string("hold") ?? "").modifiers
        switch a.kind {
        case "click":
            windowsReader.bringForward(at: at ?? Input.pointer())     // a window behind: forward first, else lost
            input.click(at: at ?? Input.pointer(), button: a.string("button") ?? "left", count: a.int("count") ?? 1,
                        hold: hold)
        case "mouse_down", "mouse_up":
            if a.kind == "mouse_down" {
                windowsReader.bringForward(at: at ?? Input.pointer())
            }
            input.press(at: at ?? Input.pointer(), down: a.kind == "mouse_down")
        case "move":
            input.move(to: at ?? Input.pointer())
        case "drag":
            input.drag(to: at ?? Input.pointer())
        case "keys":
            let combo = a.string("combo") ?? ""
            if UserShortcuts.taken(combo) {
                throw AgentError.unable("not pressed: on this Mac \(combo) is one of the user's own shortcuts")
            }
            try input.combo(combo)
        case "key_down", "key_up":
            try input.key(a.string("key") ?? "", down: a.kind == "key_down")
        case "type":
            try input.type(a.string("text") ?? "")
        case "scroll":
            input.scroll(at: at, amount: Action.notches(a.int("amount") ?? 0), horizontal: a.string("axis") == "h",
                         hold: hold)
        case "activate_app":
            try windowsReader.activate(a.string("app") ?? "")
        case "open_with":
            try windowsReader.open(a.target, with: a.string("app") ?? "")
        case "press":
            try windowsReader.press(a.target)
        case "select":
            try windowsReader.select(a.target)
        case "set_value":
            try windowsReader.setValue(a.target, a.string("value") ?? "")
        default:
            throw AgentError.bad("this desktop does not run \(a.kind)")
        }
    }

    /// A click or typing on the control `a.target` names: a click at its middle as it is now, where a click reaches it
    /// (Windows.reach); else a single left click presses it (AXPress), and typing gives it the keyboard first (its
    /// focus, else a click on it).
    private func onControl(_ a: Action) throws {
        let at = try windowsReader.reach(a.target)
        let button = a.string("button") ?? "left", count = a.int("count") ?? 1
        let hold = Keys.combo(a.string("hold") ?? "").modifiers
        let click = { (p: CGPoint) in
            self.windowsReader.bringForward(at: p)
            self.input.click(at: p, button: button, count: count, hold: hold)
        }
        if a.kind == "type" {
            if try !windowsReader.focus(a.target) {
                guard let at else {
                    throw AgentError.unable("\(a.target) does not take the keyboard, and a click cannot reach it")
                }
                chat?.standAside()
                windowsReader.bringForward(at: at)
                input.click(at: at, button: "left", count: 1, hold: [])
            }
            return try input.type(a.string("text") ?? "")
        }
        if let at {
            click(at)
        } else if button == "left" && count == 1 && hold.isEmpty {
            try windowsReader.press(a.target)
        } else {
            throw AgentError.unable("a click cannot reach \(a.target): it is covered, scrolled away or off the screen")
        }
    }

    public func composed(_ frame: Frame, on: Display, width: Int) throws -> Frame {
        try Picture.composed(frame, width: width, on: on)
    }

    public func encode(_ picture: Frame, as format: PictureFormat) throws -> [UInt8] {
        format == .webp ? try Picture.webp(picture) : try Picture.encode(picture, jpeg: format == .jpeg)
    }

    public func windows() -> [[String: Any]] {
        windowsReader.list()
    }

    public func focus() -> (window: String, app: String) {
        windowsReader.focus()
    }

    public func elements(on: Display) -> [String: Any] {
        windowsReader.elements(on: on.box)
    }

    public func controls(x: Double, y: Double) -> [[String]] {
        windowsReader.controls(x: x, y: y)
    }

    public func near(_ ask: NearAsk, on: Display) -> Nearby {
        windowsReader.near(ask, on: on.box)
    }

    public func health() -> [String: Any] {
        let p = Permissions.state()
        let missing = Permissions.missing(p)
        return ["platform": "macOS", "apps": true, "permissions": p, "missing": missing, "missing_names": Permissions.names(missing),
                "capturing": capture.running,
                "capture_error": capture.failure ?? "", "keys_watched": watch?.keys ?? false, "input": "cgevent",
                "mic": true, "dock": Self.dock(), "shortcuts": UserShortcuts.told(), "island": chat != nil]
    }

    /// The user's own shortcuts as health tells them (kalino-agent --shortcuts).
    public static func shortcutsTold() -> [[String: Any]] {
        UserShortcuts.told()
    }

    /// Apps every Mac has that people name to find or open their files, wherever the Dock keeps them: Finder (always
    /// in the Dock, though not among the apps it keeps), Preview and TextEdit. With a Dock that lacks Preview, the
    /// recognizer misheard its name in 86 of 480 test requests that said it; with these three named first, in 13
    /// (character errors 2.24% to 1.03%; 1.68% to 1.62% in the requests that do not say it).
    static let standing = ["/System/Library/CoreServices/Finder.app", "/System/Applications/Preview.app",
                           "/System/Applications/TextEdit.app"]

    /// The apps worth naming to the recognizer, by the names the Mac shows the user (in the user's language): the
    /// standing ones, then those the Dock keeps.
    public static func dock() -> [String] {
        let tiles = UserDefaults(suiteName: "com.apple.dock")?.array(forKey: "persistent-apps") as? [[String: Any]]
        let kept: [String] = (tiles ?? []).compactMap { tile in
            guard let data = tile["tile-data"] as? [String: Any], let file = data["file-data"] as? [String: Any],
                  let link = file["_CFURLString"] as? String, let url = URL(string: link), url.isFileURL else {
                return nil
            }
            return url.path
        }
        var seen = Set<String>()
        return (standing.filter { FileManager.default.fileExists(atPath: $0) } + kept).compactMap { path in
            let name = shownName(path)
            return seen.insert(name).inserted ? name : nil
        }
    }

    /// An app's name as the Mac shows it, in the user's language. This program has no bundle of its own, so
    /// Foundation localizes it as English and gives every app its English name (Preview, Mail on a Mac set to
    /// Chinese); the name comes from the app's own tables instead, in the language the user prefers among the app's:
    /// InfoPlist.loctable for the Mac's own apps, <language>.lproj/InfoPlist.strings for others. The English name when
    /// the app has neither.
    static func shownName(_ path: String) -> String {
        let english = FileManager.default.displayName(atPath: path)
        let plain = english.hasSuffix(".app") ? String(english.dropLast(4)) : english
        guard let bundle = Bundle(path: path),
              let language = Bundle.preferredLocalizations(from: bundle.localizations,
                                                           forPreferences: Locale.preferredLanguages).first else {
            return plain
        }
        let resources = URL(fileURLWithPath: path).appendingPathComponent("Contents/Resources")
        var table: [String: Any] = [:]
        if let data = try? Data(contentsOf: resources.appendingPathComponent("InfoPlist.loctable")),
           let all = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any] {
            table = all[language] as? [String: Any] ?? [:]
        } else if let data = try? Data(contentsOf: resources.appendingPathComponent(language + ".lproj")
                                                .appendingPathComponent("InfoPlist.strings")),
                  let strings = try? PropertyListSerialization.propertyList(from: data, format: nil) as? [String: Any] {
            table = strings
        }
        return (table["CFBundleDisplayName"] ?? table["CFBundleName"]) as? String ?? plain
    }

    /// A message from the core: each of protocol/'s to the window's page; how the run stands and the words heard to the
    /// overlay too, on the display in use (`on`), and what is none of them (an empty one clears it) to the overlay
    /// alone. A line of the conversation, the providers' status and a download are the page's alone; Kalino's settings
    /// the menu bar's too (its keys, and whether the user is heard all the time).
    public func show(_ what: [String: Any], on: Display) {
        let kind = Bridge.kind(of: what)
        if kind != nil {
            chat?.take(what)
        }
        switch kind {
        case .config:
            DispatchQueue.main.async { [weak self] in self?.menuBar?.took(what) }
        case .chat, .providers, .download:
            return
        case .state, .caption, nil:
            overlay.show(what, on: on)
            renewBar()                                     // the line shows at once, and moves if the bar has changed
        }
    }

    /// Kalino.app put in place by this install's agent at its start in a terminal, run by the core that started it,
    /// when the app there is missing or earlier (Placing), and said in the conversation and on the agent's output: an
    /// update by an older installer, or by uv or pipx, leaves it to here. Not by the app itself (`unless`), nor by an
    /// agent built here (AppBundle.installed). Off the main thread.
    private func placeTheApp(unless app: Bool) {
        let env = ProcessInfo.processInfo.environment
        guard !app, let parent = pid_t(env[Child.parent] ?? ""), let core = Placing.program(of: parent),
              URL(fileURLWithPath: core).lastPathComponent == "kalino",
              let me = Bundle.main.executablePath.map({ URL(fileURLWithPath: $0).resolvingSymlinksInPath().path }),
              AppBundle.installed(agent: me) else {
            return
        }
        DispatchQueue.global(qos: .utility).async { [chat] in
            do {
                if let line = try Placing.place(agent: me, core: core) {
                    print(line)
                    fflush(stdout)
                    DispatchQueue.main.async { chat?.add(["who": "note", "text": line, "tone": "ok"]) }
                }
            } catch {
                print("Kalino.app was not put in place: \(error)")
                fflush(stdout)
            }
        }
    }

    /// The app's core, run once there is one (App.Runner: `told` each time how it stands changes): the core it finds
    /// when that is of the app's version or later; else the disk image's app, opened where it is to live, installs
    /// Kalino from the package it carries first, then runs the core it put in place; and so it does when one of its own
    /// version refuses how the app starts it (an earlier build of that version). The app records where it lives
    /// (Placed), so a later version replaces it there and no second app is made; and it follows a later core (follow).
    private func startTheCore(_ start: App.Start, told: @escaping () -> Void, quit: @escaping () -> Void) {
        let me = Bundle.main.executablePath ?? CommandLine.arguments[0]
        let fm = FileManager.default
        let home = fm.homeDirectoryForCurrentUser.path
        let bundle = Bundle.main.bundleURL
        let away = bundle.path.contains("/AppTranslocation/")
            || (try? bundle.resourceValues(forKeys: [.volumeIsReadOnlyKey]).volumeIsReadOnly) == true
        if bundle.pathExtension == "app", !away, !AppBundle.installed(agent: me) {
            let env = start.environment
            try? Placed(app: bundle.path, core: Placed.read(home: home, environment: env)?.core ?? "")
                .write(home: home, environment: env)
        }
        let mine = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        let r = App.Runner(start: start, program: me, home: home, app: bundle.pathExtension == "app" ? bundle : nil,
                           version: mine, away: away,
                           temp: fm.temporaryDirectory.appendingPathComponent("kalino-install-\(UUID().uuidString)"))
        r.told = told
        r.running = { [weak self] core in DispatchQueue.main.async { self?.follow(core, quit: quit) } }
        runner = r
        DispatchQueue.global(qos: .userInitiated).async { r.begin() }      // it asks the core its version first
    }

    /// The app's core is of a later version than the app (an update by uv, pipx or an older installer leaves the app
    /// as it was): that version's agent puts its app in place (kalino-agent --place-app), and the app opens again as
    /// it, where it lives, the core stopped first (`quit`). Off the main thread.
    private func follow(_ core: Child, quit: @escaping () -> Void) {
        guard let mine = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String else {
            return
        }
        DispatchQueue.global(qos: .utility).async {
            let runnable = { (path: String) in FileManager.default.isExecutableFile(atPath: path) }
            guard let theirs = App.version(of: core.program), AppBundle.later(theirs, than: mine) == true,
                  let agent = App.agents(of: core.program).first(where: runnable) else {
                return
            }
            let p = Process()
            p.executableURL = URL(fileURLWithPath: agent)
            p.arguments = ["--place-app", "--core", core.program]
            p.standardInput = FileHandle.nullDevice
            p.standardOutput = FileHandle.nullDevice
            p.standardError = FileHandle.nullDevice
            guard (try? p.run()) != nil else {
                return
            }
            let deadline = Date().addingTimeInterval(60)
            while p.isRunning && Date() < deadline {
                Thread.sleep(forTimeInterval: 0.05)
            }
            guard !p.isRunning, p.terminationStatus == 0 else {
                return
            }
            DispatchQueue.main.async {
                let again = NSWorkspace.OpenConfiguration()
                again.createsNewApplicationInstance = true
                core.stop()
                let home = FileManager.default.homeDirectoryForCurrentUser.path
                let lives = Placed.read(home: home, environment: ProcessInfo.processInfo.environment)?.app
                    ?? Bundle.main.bundlePath
                NSWorkspace.shared.openApplication(at: URL(fileURLWithPath: lives), configuration: again) { _, _ in }
                quit()
            }
        }
    }

    /// A page in the user's browser (a sign-in the core started); false when the Mac would not open it.
    public func moveIsland(to top: (x: Double, y: Double)) throws -> Bool {
        guard let chat else {
            return false
        }
        let done = DispatchSemaphore(value: 0)
        DispatchQueue.main.async {
            chat.island.move(to: top)
            done.signal()
        }
        guard done.wait(timeout: .now() + 2) == .success else {
            throw AgentError.unable("the island did not move: the app did not answer in 2 s")
        }
        return true
    }

    public func open(_ url: String) -> Bool {
        guard let u = URL(string: url) else {
            return false
        }
        let done = DispatchSemaphore(value: 0)
        let opened = Box(false)
        DispatchQueue.main.async {
            opened.value = NSWorkspace.shared.open(u)
            done.signal()
        }
        return done.wait(timeout: .now() + 5) == .success && opened.value
    }

    public var microphone: ((([UInt8]) -> Bool) throws -> Void)? {
        { [mic] take in try mic.stream(take) }
    }

    public var playing: ((([UInt8]) -> Bool) throws -> Void)? {
        { take in try SystemAudio().stream(take) }
    }

    private var opened: Opened?

    /// Serve, and run AppKit's loop on the main thread for the overlay and the watch on the user's hand; as the app
    /// (`start`), with its window shown and its core run (startTheCore), stopped before the app quits. Never returns.
    public func run(agent: Agent, server: HTTPServer, app start: App.Start? = nil) -> Never {
        input.pressed = { [hand = agent.hand] in hand.pressed }    // typing heeds the user taking over
        server.start()
        Recordings.stopOnEveryEnd()                     // the screen's and the sound's recordings end before it does
        let app = NSApplication.shared
        // As the app the user opened: in the Dock, with its menu, and opened again its window shows. Started by kalino
        // in a terminal: the menu bar's icon alone.
        app.setActivationPolicy(start == nil ? .accessory : .regular)
        overlay.setUp()
        let web = chat
        web?.inbox = agent.inbox
        web?.setUp()
        overlay.island = web != nil
        let m = MenuBar(agent: agent, overlay: overlay, chat: web)
        web?.app = { [weak m, weak web] kind, event in
            let on = event["on"] as? Bool ?? false
            switch kind {
            case .stop:
                m?.stop()
            case .quit:
                m?.quit()
            case .listen:
                m?.listen(on)
            case .drag:
                web?.drag()
            case .permissions:
                Permissions.open(event["open"] as? String ?? "")
            case .shortcut:
                m?.changeKey()
            case .unfold:
                web?.show(true)
            case .hide, .minimize, .layout, .folder, .fit, .key:   // the window's own, the island's; keys the Mac sees
                break
            }
        }
        bar.icon = { [weak m] in m?.window }
        bar.changed = { [overlay, capture, weak m] now in
            (capture.redraws.quiet, capture.redraws.own) = (now.strip, now.icon)
            overlay.bar = now
            m?.seen = now.room != nil
        }
        m.moved = { [bar] in bar.stirred() }
        m.setUp()
        menuBar = m
        bar.stirred()
        agent.onChange = { [weak m, weak web] in
            m?.refresh()
            DispatchQueue.main.async { web?.tellStanding() }
        }
        web?.standing = { [weak self, weak m, agent] in
            Bridge.standing(missing: Permissions.missing(Permissions.state()), ear: agent.ear, keys: m?.keyNames ?? "",
                            core: start == nil ? nil : self?.runner?.standing ?? (false, []))
        }
        m.keysChanged = { [weak web] in web?.tellStanding() }
        m.languageChanged = { [weak web, weak m, weak self] in       // the page, the menu and the app's menu in it
            web?.relanguage()
            if let m, self?.opened != nil {
                NSApp.mainMenu = Opened.menu(bar: m)
            }
        }
        web?.tellStanding()
        placeTheApp(unless: start != nil)
        if let start {
            m.beforeQuit = { [weak self] in self?.runner?.stop() }
            let opened = Opened(reopen: { [weak web] in web?.show(true) }, quitting: { [weak self] in self?.runner?.stop() })
            app.delegate = opened
            self.opened = opened                           // the app holds its delegate weakly
            app.mainMenu = Opened.menu(bar: m)
            startTheCore(start, told: { [weak web] in DispatchQueue.main.async { web?.tellStanding() } },
                         quit: { [weak m] in m?.quit() })
        }
        let w = Watch(agent: agent, input: input)
        w.menuBar = m
        w.chat = web
        w.start()
        watch = w
        m.watching(keys: w.keys)
        capture.follow()                                   // after the overlay exists, so it is left out
        NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification,
                                               object: nil, queue: .main) { [overlay, capture, bar] _ in
            overlay.follow()                               // the displays changed: the one in use is covered,
            capture.follow()                               // and captured, afresh
            bar.stirred()
        }
        // Into a full-screen app the menu bar goes, and it comes back out of it; another app in front has other menus.
        hiding = app.observe(\.currentSystemPresentationOptions) { [bar] _, _ in bar.stirred() }
        for name in [NSWorkspace.activeSpaceDidChangeNotification, NSWorkspace.didActivateApplicationNotification] {
            NSWorkspace.shared.notificationCenter.addObserver(forName: name, object: nil, queue: .main) { [bar] _ in
                bar.stirred()
            }
        }
        // the system asks the user (once for each); not for the microphone in a typed session (Needed). The app's
        // window asks for each in its first start's guide.
        let asked = Needed.asked(missing: Permissions.missing(Permissions.state()),
                                 heard: Needed.heard(ProcessInfo.processInfo.environment))
        if !asked.isEmpty && start == nil {
            print("missing permissions: \(asked.joined(separator: ", ")) (kalino-agent --check names them)")
            fflush(stdout)
            Permissions.request(asked)
        }
        app.run()
        exit(0)
    }
}
/// The app's side of AppKit, where the user opened Kalino as an app (in the Dock): opened again (its Dock icon, or
/// Kalino.app from Applications while it runs) its window shows; quit (the Dock icon's menu, the app's menu, ⌘Q) its
/// core is stopped first.
final class Opened: NSObject, NSApplicationDelegate {
    private let reopen: () -> Void
    private let quitting: () -> Void

    init(reopen: @escaping () -> Void, quitting: @escaping () -> Void) {
        self.reopen = reopen
        self.quitting = quitting
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        reopen()
        return false
    }

    func applicationWillTerminate(_ notification: Notification) {
        quitting()
    }

    /// The app's menu at the top of the screen while it is in front: the window's settings, and quitting it.
    static func menu(bar: MenuBar) -> NSMenu {
        let main = NSMenu(), item = NSMenuItem(), app = NSMenu()
        main.addItem(item)
        item.submenu = app
        let settings = app.addItem(withTitle: Lang.tr("Settings…"), action: #selector(MenuBar.openSettings), keyEquivalent: ",")
        settings.target = bar
        app.addItem(.separator())
        let quit = app.addItem(withTitle: Lang.tr("Quit Kalino"), action: #selector(MenuBar.quit), keyEquivalent: "q")
        quit.target = bar
        return main
    }
}
#endif
