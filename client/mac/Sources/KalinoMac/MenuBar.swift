#if os(macOS)
import AppKit
import KalinoCore

/// The agent in the menu bar, at the top right, the way QVoice sits there: an icon, as wide as Kalino's mark and never
/// wider (the mark in the bar's own colour: looking about while the user is heard and hopping as the user speaks
/// (Mascot), grey with no core connected), and a menu: the window's settings, how things stand and the key to press,
/// start and stop listening, listen all the time, stop what is under way, show or hide the conversation (its own
/// shortcut too), change the key, update Kalino (to the later version the core names, where it names one), quit. What
/// it shows is the agent's MenuState; the models and the rest of the settings are the window's (WebPanel), which the
/// menu opens. It starts hearing the user all the time (on a
/// small screen the icon may be hidden behind the notch, with no menu to turn listening on from), until the user taps
/// the trigger key (TriggerKey); then a tap starts hearing the user and a tap stops it, the core stopping it a few
/// seconds after a finished sentence, and tapped twice quickly the user is heard all the time again. Esc stops what is
/// under way and the listening. While the user is not heard the microphone reaches the core as silence (Agent.ear).
final class MenuBar: NSObject, NSMenuDelegate {
    static let triggerKey = "triggerKeys"
    private let agent: Agent
    private let overlay: Overlay
    private let chat: WebPanel?                  // the window, when its page is there
    private var item: NSStatusItem?
    private let menu = NSMenu()
    private(set) var trigger: Trigger!
    private var keysWatched = true               // Input Monitoring allowed: the trigger key and Esc are seen
    private var pulse: Timer?                    // while the user is heard: when the mark is looked at next
    private let mascot = Mascot()
    private var pose = Pose()                    // the mark as drawn now
    private var looks: NSKeyValueObservation?
    var moved: (() -> Void)?                     // the icon went elsewhere on the bar, as others came or went
    var seen = true {                            // the bar is on the screen: with it hidden, the mark keeps still
        didSet { move() }
    }

    init(agent: Agent, overlay: Overlay, chat: WebPanel?) {
        self.agent = agent
        self.overlay = overlay
        self.chat = chat
    }

    /// The keys that start and stop the listening, as the core's settings say (right Command until they do).
    private var keys = [TriggerKey.rightCommand]

    /// The keys that start and stop the listening, as the user's language names them.
    var keyNames: String {
        TriggerKey.names(keys)
    }

    var keysChanged: (() -> Void)?               // the keys are others now
    var languageChanged: (() -> Void)?           // the core speaks another language now
    var beforeQuit: (() -> Void)?                // what is done before the app quits (the app's core stopped)

    private var hint: String {
        MenuBar.hint(keysWatched: keysWatched, always: agent.ear.always, keys: keyNames)
    }

    /// What the menu says of the keys that start and stop the listening, named `keys`: which they are, or, while they
    /// are not seen, that Input Monitoring is missing (the menu's next item opens where it is given).
    static func hint(keysWatched: Bool, always: Bool, keys: String) -> String {
        keysWatched ? Lang.tr("Shortcut: {keys}", ["keys": keys]) : Lang.tr("Shortcut needs Input Monitoring")
    }

    /// The card at the top of the menu: how things stand (`s`), in its colour, and what the keys named `keys` do.
    static func card(_ s: MenuState, keysWatched: Bool, keys: String) -> [MenuCard.Row] {
        [MenuCard.Row(symbol: s.symbol, color: s.hears ? .systemRed : s.connected ? .systemBlue : .systemOrange,
                      text: s.line),
         MenuCard.Row(symbol: keysWatched ? "keyboard" : "exclamationmark.triangle.fill",
                      color: keysWatched ? .secondaryLabelColor : .systemRed,
                      text: hint(keysWatched: keysWatched, always: s.always, keys: keys), small: true)]
    }

    /// The icon, the trigger and the first line of the conversation; on the main thread.
    func setUp() {
        agent.ear.always = true                          // until the core's settings say (took)
        trigger = Trigger(codes: keys, fired: { [weak self] in
            guard let self else { return }
            listen(!agent.ear.hears)
        }, twice: { [weak self] in self?.always(true) })
        let item = NSStatusBar.system.statusItem(withLength: Mark.icon.size.width)
        menu.delegate = self
        fill()
        item.menu = menu
        item.button?.imagePosition = .imageOnly
        item.button?.imageScaling = .scaleNone
        item.button?.image = Mark.icon
        self.item = item
        looks = item.button?.observe(\.effectiveAppearance, options: [.initial]) { [overlay] button, _ in
            overlay.barLook = button.effectiveAppearance
        }
        for name in [NSWindow.didMoveNotification, NSWindow.didResizeNotification] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                if let window = self?.window, note.object as? NSWindow === window {
                    self?.moved?()
                }
            }
        }
        Loudness.shared.heard { [weak self] loudness in      // a voice, on the microphone's thread: the mark wakes
            if loudness >= Mascot.speaking {
                DispatchQueue.main.async { self?.wake() }
            }
        }
        draw()
    }

    /// The window AppKit has the icon in, on the bar in use when there are several displays.
    var window: NSWindow? {
        item?.button?.window
    }

    /// Whether the user's keys are seen (Watch, with Input Monitoring): without them the trigger and Esc do nothing,
    /// and the menu and the conversation say so.
    func watching(keys: Bool) {
        keysWatched = keys
        if !keys {
            chat?.add(["who": "note", "text": hint, "tone": "error"])
        }
        draw()
    }

    /// Show the agent's state anew; from any thread.
    func refresh() {
        DispatchQueue.main.async { [self] in
            draw()
        }
    }

    /// Esc from the user (Watch): hearing for now ends, as the core stops what is under way; all the time stays.
    func escaped() {
        if agent.ear.listening {
            rest()
        }
    }

    /// Hearing for now ends, and the hint that said so goes; all the time stays as it is.
    private func rest() {
        agent.ear.stop()
        overlay.hint("")
    }

    /// Hear the user now, or nothing at all, all the time included (Ear.listen): the menu's item, the trigger key, or
    /// the window's microphone.
    func listen(_ on: Bool) {
        agent.ear.listen(on)                             // the agent tells us to refresh
        let s = agent.menuState()
        overlay.hint(on ? (s.connected ? Lang.tr("Listening…") : Lang.tr("Not connected")) : "")
    }

    /// The icon as things stand; on the main thread. The menu is filled as it opens (menuNeedsUpdate): filled as each
    /// status came, it closed the submenu the user was in.
    private func draw() {
        let s = agent.menuState()
        if let button = item?.button {
            let says = "Kalino" + Lang.tr(": ") + s.line
            button.appearsDisabled = !s.connected
            button.toolTip = says
            button.setAccessibilityLabel(says)
        }
        mascot.still = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        move()
    }

    /// A voice while the mark keeps still until its next glance: it moves now.
    private func wake() {
        if let pulse, pulse.fireDate.timeIntervalSinceNow > 1 / Mascot.fps {
            move()
        }
    }

    /// The mark as it stands now, drawn only when it looks different, and looked at again when it next may
    /// (Mascot.rest). It is alive while someone hears the user: a core connected, the ear open; and while the bar is on
    /// the screen.
    private func move() {
        let s = agent.menuState(), now = monotonic()
        let alive = s.hears && s.connected && seen
        let next = mascot.step(at: now, hears: alive, loudness: Loudness.shared.recent.last ?? 0).drawn
        if next != pose {
            pose = next
            item?.button?.image = Mark.image(height: Mark.high, pose: next)
        }
        pulse?.invalidate()
        pulse = nil
        guard alive else {
            return
        }
        let rest = mascot.rest(after: now)
        let timer = Timer(timeInterval: rest, repeats: false) { [weak self] _ in self?.move() }
        timer.tolerance = rest / 10
        RunLoop.main.add(timer, forMode: .common)              // with a menu open too
        pulse = timer
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        fill()
    }

    /// The menu as things stand: the window's settings (the models are there); how things stand and what the user's
    /// hand can do about it (listening all the time, stopping, the window); the trigger key; updating and quitting Kalino.
    private func fill() {
        let s = agent.menuState()
        menu.removeAllItems()
        if chat != nil {
            add(Lang.tr("Settings…"), #selector(openSettings)).image = NSImage(systemSymbolName: "gearshape",
                                                                             accessibilityDescription: nil)
            menu.addItem(.separator())
        }
        menu.addItem(MenuCard.item(MenuBar.card(s, keysWatched: keysWatched, keys: keyNames)))
        if !keysWatched {
            add(Lang.tr("Open Input Monitoring Settings…"), #selector(openInputMonitoring))
        }
        add(Lang.tr("Always listen"), #selector(toggleAlways)).state = s.always ? .on : .off
        add(Lang.tr("Stop"), #selector(stopWork))
        if let chat {
            menu.addItem(.separator())
            let hide = chat.shown
            let talk = add(hide ? Lang.tr("Hide window") : Lang.tr("Show window"),
                           #selector(toggleChat))
            talk.image = NSImage(systemSymbolName: hide ? "eye.slash" : "bubble.left.and.bubble.right",
                                 accessibilityDescription: nil)
            if let keys = chat.shortcut {
                talk.keyEquivalent = keys.letter
                talk.keyEquivalentModifierMask = keys.flags
            }
        }
        menu.addItem(.separator())
        add(Lang.tr("Change shortcut…"), #selector(changeKey))
        add(Lang.tr("Reset shortcut"), #selector(resetKey))
        menu.addItem(.separator())
        let update = add(s.updateTitle, #selector(updateKalino))
        update.image = NSImage(systemSymbolName: "arrow.down.circle", accessibilityDescription: nil)
        update.subtitle = s.update.current.isEmpty ? nil : s.update.current      // this version, as the window's row
        if !s.update.pick {
            update.action = nil                                                   // nothing to do now: grey
        }
        add(Lang.tr("Quit Kalino"), #selector(quit))
    }

    @discardableResult
    private func add(_ title: String, _ action: Selector) -> NSMenuItem {
        let i = NSMenuItem(title: title, action: action, keyEquivalent: "")
        i.target = self
        menu.addItem(i)
        return i
    }

    @objc private func toggleAlways() {
        always(!agent.ear.always)
    }

    /// Heard all the time or not; hearing for now stays as it is. The menu's item, the trigger key tapped twice, or the
    /// window's settings.
    func always(_ on: Bool) {
        agent.ear.always = on
        agent.inbox.post(Setting.configure(Setting.alwaysListen, on))       // kept by the core, which says it back
        overlay.hint(on ? Lang.tr("Always listen: on", ["keys": keyNames])
                        : Lang.tr("Always listen: off"))
        draw()
    }

    @objc private func openInputMonitoring() {
        Permissions.open("input")
    }

    @objc private func stopWork() {
        stop()
    }

    /// Stop what is under way and the hearing for now, as Esc does (the core hears it): the menu's item, or the stop
    /// in the window's page. All the time stays as it is.
    func stop() {
        rest()
        agent.hand.escaped(at: monotonic())
    }

    @objc private func toggleChat() {
        chat?.toggle()
    }

    @objc func openSettings() {
        chat?.settings()
    }

    /// Kalino updated as kalino update does it: the core is asked to (its inbox), and the window's settings, where the
    /// update shows how it goes, are opened.
    @objc private func updateKalino() {
        agent.inbox.post(["kind": "update"])
        chat?.settings()
    }

    /// The next key the user presses taken as the shortcut: the menu's Change shortcut…, or the settings' Change in
    /// the window.
    @objc func changeKey() {
        overlay.hint(Lang.tr("Press a new shortcut"))
        trigger.capture { [weak self] codes in
            self?.captured(codes)
        }
    }

    private func captured(_ codes: [Int]) {
        checks += 1                                         // a check still going for keys picked before counts no more
        if codes == [Int(Keys.named["escape"] ?? 0)] {
            overlay.hint("")
            return
        }
        if codes.count == 1 ? TriggerKey.typing(codes[0]) : TriggerKey.Chord.of(codes)?.types == true {
            overlay.hint(Lang.tr("{key} can't be a shortcut", ["key": TriggerKey.names(codes)]))
            return
        }
        setKeys(codes)
    }

    @objc private func resetKey() {
        setKeys([TriggerKey.rightCommand])
    }

    /// Shortcuts picked so far, the latest one's number: a check that ends after another was picked counts for nothing.
    private var checks = 0

    /// Keys picked as the shortcut: a combination someone else presses already (another app's menu, the system's) is
    /// left to them, and the user told whose it is.
    private func setKeys(_ codes: [Int]) {
        checks += 1
        guard let chord = TriggerKey.Chord.of(codes) else {
            take(codes)
            return
        }
        let (mine, apps) = (checks, UserShortcuts.apps())
        DispatchQueue.global().async { [weak self] in
            let user = UserShortcuts.user(of: Clash(chord), apps: apps)
            DispatchQueue.main.async {
                guard let self, self.checks == mine else {
                    return                                  // keys picked again meanwhile: the later ones count
                }
                if let user {
                    self.overlay.hint(UserShortcuts.said(TriggerKey.names(codes), user))
                } else {
                    self.take(codes)
                }
            }
        }
    }

    private func take(_ codes: [Int]) {
        let before = trigger.codes
        trigger.codes = codes
        guard trigger.works else {
            trigger.codes = before
            overlay.hint(Lang.tr("{keys} is used by another app", ["keys": TriggerKey.names(codes)]))
            return
        }
        keys = codes
        agent.inbox.post(Setting.configure(Setting.listenKey, codes))       // kept by the core, which says it back
        overlay.hint(Lang.tr("Shortcut: {keys}", ["keys": keyNames]))
        keysChanged?()
    }

    /// Kalino's settings as the core keeps them (its config message): the keys and whether the user is heard all the
    /// time, done here. Keys an older Kalino kept in this Mac's defaults (triggerKey) go to the core once, where the
    /// core has its default, and leave the defaults; on the main thread.
    func took(_ config: [String: Any]) {
        if let language = config["language"] as? String, Lang.use(language) {
            languageChanged?()
        }
        if let codes = Setting.value(config, Setting.listenKey) as? [Int], !codes.isEmpty, codes != keys {
            keys = codes
            trigger.codes = codes
            keysChanged?()
        }
        // the setting changed: checked against the setting, never against the microphone turned off
        if let all = Setting.value(config, Setting.alwaysListen) as? Bool, all != agent.ear.setting {
            agent.ear.always = all
            draw()
        }
        if let older = UserDefaults.standard.array(forKey: MenuBar.triggerKey) as? [Int] {
            if !older.isEmpty, older != [TriggerKey.rightCommand], Setting.atDefault(config, Setting.listenKey) {
                agent.inbox.post(Setting.configure(Setting.listenKey, older))
            }
            UserDefaults.standard.removeObject(forKey: MenuBar.triggerKey)
        }
    }

    /// Quit Kalino: the menu's item, or the window's page; the app's core first.
    @objc func quit() {
        beforeQuit?()
        NSApp.terminate(nil)
    }
}
#endif
