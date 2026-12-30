import Foundation

/// The agent as the app the user opens (Kalino.app): it holds the window and runs the core as its child, which in a
/// terminal starts the agent instead. It is the app when asked (--app), or when it runs from an app's bundle that no
/// core started (a core names itself in KALINO_PARENT to the agent it starts).
public enum App {
    /// The variable that names the core for a build of one's own (a checkout).
    public static let coreVariable = "KALINO_CORE"

    /// Whether the agent is the app: asked to be, or run from an app's bundle by no core.
    public static func wanted(arguments: [String], environment: [String: String], bundled: Bool) -> Bool {
        arguments.contains("--app") || (bundled && (environment[Child.parent] ?? "").isEmpty)
    }

    /// The core the app runs: the one KALINO_CORE names, else the one this Mac keeps for the app (`recorded`: Placed),
    /// else kalino beside the agent's program (a link to it followed), else the user's (~/.local/bin/kalino, where an
    /// install puts it). The first that is there; the first named when none is (the app says it is gone).
    public static func core(environment: [String: String], recorded: String?, program: String, home: String) -> String {
        let beside = URL(fileURLWithPath: program).resolvingSymlinksInPath().deletingLastPathComponent()
            .appendingPathComponent("kalino").path
        let named = [environment[coreVariable], recorded].compactMap { $0 }.filter { !$0.isEmpty }
        let all = named + [beside, URL(fileURLWithPath: home).appendingPathComponent(".local/bin/kalino").path]
        return all.first { FileManager.default.isExecutableFile(atPath: $0) } ?? all[0]
    }

    /// Where a Mac's agent is in an install, beside the core or in its share/kalino: inside Kalino.app, the app it is
    /// the program of (crates/desktop/src/own.rs, MAC_AGENT).
    public static let agent = AppBundle.name + "/Contents/MacOS/" + AppBundle.program

    /// Where the agent of the core at `core` is (its link followed), as the core finds it (own.rs, Spot::Beside and
    /// Spot::Shared): beside it (the installer's folder), or in share/kalino beside its bin (a wheel's, as uv and pipx
    /// install it).
    public static func agents(of core: String) -> [String] {
        let folder = URL(fileURLWithPath: core).resolvingSymlinksInPath().deletingLastPathComponent()
        return [folder.appendingPathComponent(agent).path,
                folder.deletingLastPathComponent().appendingPathComponent("share/kalino").appendingPathComponent(agent)
                    .path]
    }

    /// The app whose program is at `program` (its link followed): the .app holding it in Contents/MacOS; nil for a
    /// program of no app.
    public static func bundle(of program: String) -> URL? {
        let folder = URL(fileURLWithPath: program).resolvingSymlinksInPath().deletingLastPathComponent()
        let contents = folder.deletingLastPathComponent(), app = contents.deletingLastPathComponent()
        return folder.lastPathComponent == "MacOS" && contents.lastPathComponent == "Contents"
            && app.pathExtension == "app" ? app : nil
    }

    /// What the app needs to run its core: where its agent listens and the file of its token, and its environment.
    public struct Start {
        public let url: String
        public let tokenFile: String
        public let environment: [String: String]

        public init(url: String, tokenFile: String, environment: [String: String]) {
            (self.url, self.tokenFile, self.environment) = (url, tokenFile, environment)
        }

        /// The core the app at `program` runs now (App.core), with what this Mac keeps for `home` (Placed).
        public func core(program: String, home: String) -> String {
            App.core(environment: environment, recorded: Placed.read(home: home, environment: environment)?.core,
                     program: program, home: home)
        }
    }

    /// The package the app carries (the disk image's: its Contents/Resources/package, with the installer in it); nil
    /// for an app that carries none.
    public static func carried(by app: URL) -> URL? {
        let carried = app.appendingPathComponent("Contents/Resources").appendingPathComponent(AppBundle.package)
        return FileManager.default.fileExists(atPath: carried.appendingPathComponent("install.sh").path) ? carried : nil
    }

    /// The folder the disk image's app installs Kalino from (KALINO_PACKAGE), made in `temp`: the package the app
    /// carries (copied plain) with the app itself in it, by a link, where an unpacked package has its Kalino.app. nil
    /// for an app that carries none.
    public static func package(of app: URL, in temp: URL) throws -> URL? {
        let fm = FileManager.default
        guard let carried = carried(by: app) else {
            return nil
        }
        let folder = temp.appendingPathComponent("kalino-package", isDirectory: true)
        try copy(plain: carried, to: folder)
        try fm.createSymbolicLink(at: folder.appendingPathComponent(AppBundle.name), withDestinationURL: app)
        return folder
    }

    /// `from` copied to `to` as plain files and folders, each file's mode kept and nothing more. A Mac keeps the
    /// quarantine of a downloaded disk image on every file of the app dragged out of it; a copy that kept it too would
    /// be stopped as an unopened download when the installer ran it, or the core started from it. A downloaded
    /// package, unpacked, carries none either.
    static func copy(plain from: URL, to: URL) throws {
        let fm = FileManager.default
        var folder: ObjCBool = false
        guard fm.fileExists(atPath: from.path, isDirectory: &folder) else {
            return
        }
        if folder.boolValue {
            try fm.createDirectory(at: to, withIntermediateDirectories: true)
            for item in try fm.contentsOfDirectory(atPath: from.path) {
                try copy(plain: from.appendingPathComponent(item), to: to.appendingPathComponent(item))
            }
        } else {
            try Data(contentsOf: from).write(to: to)
            if let mode = try fm.attributesOfItem(atPath: from.path)[.posixPermissions] {
                try fm.setAttributes([.posixPermissions: mode], ofItemAtPath: to.path)
            }
        }
    }

    /// What installs from such a folder: its install.sh, run by sh, told the folder (KALINO_PACKAGE) and no release to
    /// download (KALINO_FROM left out).
    public static func installing(_ folder: URL, environment: [String: String])
        -> (program: String, arguments: [String], environment: [String: String]) {
        var env = environment
        env["KALINO_FROM"] = nil
        env["KALINO_PACKAGE"] = folder.path
        return ("/bin/sh", [folder.appendingPathComponent("install.sh").path], env)
    }

    /// The version the core at `core` says it is (kalino --version); nil when it says none within `within` seconds.
    public static func version(of core: String, within: Double = 5) -> String? {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: core)
        p.arguments = ["--version"]
        p.standardInput = FileHandle.nullDevice
        let out = Pipe()
        p.standardOutput = out
        p.standardError = FileHandle.nullDevice
        guard (try? p.run()) != nil else {
            return nil
        }
        let deadline = monotonic() + within
        while p.isRunning && monotonic() < deadline {
            Thread.sleep(forTimeInterval: 0.02)
        }
        if p.isRunning {
            p.terminate()
            return nil
        }
        return AppBundle.version(said: String(decoding: out.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self))
    }

    /// Whether the app installs Kalino from the package it carries (`carries`) before it runs a core: when it finds
    /// none there (`theirs` nil), or one of a version before its own (`mine`). One of its own version or later runs as
    /// it is, and so does one that says no version ("") or one that cannot be read (AppBundle.numbers). Once the core
    /// it ran ended refusing how the app starts it (`refused`, Child), it installs for one of its own version too (an
    /// earlier build of that version, as a candidate before the release is) and for one that says none or cannot be
    /// read. A later one is never replaced (no going back: a later one puts its own app in place, which the app then
    /// opens as); refusing, it is not started again (Child).
    public static func installs(theirs: String?, mine: String, carries: Bool, refused: Bool) -> Bool {
        guard carries else {
            return false
        }
        guard let theirs, !theirs.isEmpty else {
            return theirs == nil || refused
        }
        guard let ahead = AppBundle.later(mine, than: theirs), let behind = AppBundle.later(theirs, than: mine) else {
            return refused
        }
        return ahead || (refused && !behind)
    }

    /// What the app runs the core with: the session's start, on the agent at `url` with its token in `tokenFile`.
    public static func arguments(url: String, tokenFile: String) -> [String] {
        ["start", "--agent", url, "--agent-token-file", tokenFile]
    }
}
