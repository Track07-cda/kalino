import Foundation
#if canImport(Glibc)
import Glibc
#endif

/// Kalino.app: built whole and signed as a release is packaged (kalino-bundle, then Kalino's own signature), and put in
/// place on a Mac unchanged (Placing), so its signature holds and macOS keeps its permissions from one version to the
/// next. It holds the agent, the window's page and an icon; the app on the disk image holds the whole package too, to
/// install from on its first start. What is this Mac's own (where the app lives, which core it runs) is kept beside it,
/// in Kalino's folder (Placed): writing into the app would break its seal.
public enum AppBundle {
    public static let name = "Kalino.app"
    public static let identifier = "com.anycua.kalino"
    public static let program = "kalino-agent"
    public static let icon = "Kalino"                       // Contents/Resources/Kalino.icns
    /// Where the package is in the disk image's app: Contents/Resources/package, a folder the installer takes as a
    /// release (KALINO_FROM).
    public static let package = "package"
    /// What an installer writes beside the programs it put in place (RECORD, crates/wire/src/folder.rs).
    public static let record = "installed.txt"
    /// What the Mac says the microphone is for as it asks, in English; in another language from the languages file
    /// (InfoPlist.strings).
    public static let hearing = "Kalino uses the microphone to hear your requests while listening is on"
    /// Where an app the user drags from the disk image goes, and where it is looked for first.
    public static let applications = "/Applications"

    /// The Info.plist of the app of version `version`.
    public static func info(version: String) -> [String: Any] {
        ["CFBundleIdentifier": identifier, "CFBundleName": "Kalino", "CFBundleDisplayName": "Kalino",
         "CFBundleExecutable": program, "CFBundlePackageType": "APPL", "CFBundleInfoDictionaryVersion": "6.0",
         "CFBundleShortVersionString": version, "CFBundleVersion": version, "CFBundleIconFile": icon,
         "CFBundleDevelopmentRegion": "en", "LSUIElement": true, "LSMinimumSystemVersion": "15.0",
         "NSHighResolutionCapable": true, "NSMicrophoneUsageDescription": hearing]
    }

    /// A language's InfoPlist.strings: what the Mac says the microphone is for, `hearing` in that language.
    public static func strings(hearing: String) -> String {
        let quoted = hearing.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
        return "\"NSMicrophoneUsageDescription\" = \"\(quoted)\";\n"
    }

    /// The version a core says it is (kalino --version: "kalino 0.1.9"); nil for no answer.
    public static func version(said: String) -> String? {
        said.split(whereSeparator: \.isWhitespace).last.map(String.init).flatMap { v in
            v.first?.isNumber == true ? v : nil
        }
    }

    /// A version's numbers, part by part (0.10.0: 0, 10, 0), as kalino update reads a version
    /// (crates/kalino/src/update.rs, numbers): each part a number. Nil for one that cannot be read: a part that is no
    /// number (0.3.0-rc1, 1..2, an empty one), or a number too large.
    public static func numbers(_ version: String) -> [UInt64]? {
        let parts = version.split(separator: ".", omittingEmptySubsequences: false).map { part in
            part.allSatisfy { $0.isASCII && $0.isNumber } ? UInt64(part) : nil
        }
        return parts.contains(nil) ? nil : parts.compactMap { $0 }
    }

    /// Whether version `a` comes after `b`: part by part as numbers (0.10.0 after 0.9.0), a missing part 0; as
    /// kalino update compares them. Nil where one of the two cannot be read (numbers): it is never taken for a number.
    public static func later(_ a: String, than b: String) -> Bool? {
        guard let x = numbers(a), let y = numbers(b) else {
            return nil
        }
        for k in 0..<max(x.count, y.count) {
            let (p, q) = (k < x.count ? x[k] : 0, k < y.count ? y[k] : 0)
            if p != q {
                return p > q
            }
        }
        return false
    }

    /// The Info.plist of an app, when there is one there.
    public static func info(of app: URL) -> [String: Any]? {
        (try? Data(contentsOf: app.appendingPathComponent("Contents/Info.plist")))
            .flatMap { try? PropertyListSerialization.propertyList(from: $0, format: nil) as? [String: Any] }
    }

    /// Put the app at `app` (built and signed as the release was packaged) where Kalino.app lives on this Mac (`home`;
    /// destination), unchanged so its signature holds: copied beside where it goes and swapped in in one step. An app
    /// there of its version or a later one stays, and so does the app itself where it lives already. Where it lives
    /// and the core it runs (`core`) are kept beside it (Placed, in Kalino's folder for `home` and `environment`). Into
    /// `folder` when given (a check), with nothing kept. Where it went, or nil when the app there stays.
    @discardableResult
    public static func place(app: URL, core: String, home: String, environment: [String: String],
                             into folder: URL? = nil) throws -> URL? {
        guard let version = info(of: app)?["CFBundleShortVersionString"] as? String else {
            throw AgentError.unable("\(app.path) is no Kalino.app")
        }
        let fm = FileManager.default
        let goes = folder.map { $0.appendingPathComponent(name).path }
            ?? destination(placed: Placed.read(home: home, environment: environment), home: home) {
                fm.fileExists(atPath: $0)
            }
        let there = URL(fileURLWithPath: goes)
        let keep = {
            if folder == nil {
                try? Placed(app: goes, core: stable(core: core, home: home)).write(home: home, environment: environment)
            }
        }
        guard there.resolvingSymlinksInPath() != app.resolvingSymlinksInPath(),
              replaces(info(of: there), version: version) else {
            keep()
            return nil
        }
        let within = there.deletingLastPathComponent()
        try fm.createDirectory(at: within, withIntermediateDirectories: true)
        let made = within.appendingPathComponent(".\(name).\(UUID().uuidString)")
        do {
            try fm.copyItem(at: app.resolvingSymlinksInPath(), to: made)
            if fm.fileExists(atPath: goes) {
                _ = try fm.replaceItemAt(there, withItemAt: made)
            } else {
                try fm.moveItem(at: made, to: there)
            }
        } catch {
            try? fm.removeItem(at: made)
            throw error
        }
        keep()
        return there
    }

    /// Whether the app there (`there`: its Info.plist; nil, none) gives way to one of version `version`: none there,
    /// one whose version cannot be read (as one with none), or an earlier one.
    public static func replaces(_ there: [String: Any]?, version: String) -> Bool {
        guard let was = there?["CFBundleShortVersionString"] as? String, numbers(was) != nil else {
            return true
        }
        return later(version, than: was) == true
    }

    /// Where the app goes, so that there is only ever one: where it lives already (`placed`, as recorded), else where
    /// a drag from the disk image put it, else the user's own Applications in `home`; `exists` tells whether an app is
    /// at a path.
    public static func destination(placed: Placed?, home: String, exists: (String) -> Bool) -> String {
        if let app = placed?.app, !app.isEmpty, exists(app) {
            return app
        }
        let dragged = URL(fileURLWithPath: applications).appendingPathComponent(name).path
        return exists(dragged) ? dragged : URL(fileURLWithPath: home).appendingPathComponent("Applications")
            .appendingPathComponent(name).path
    }

    /// The core the app is to run: the user's own link to it (`home`/.local/bin/kalino), where that leads to the same
    /// program as `core` (an update moves it to the newer version); else `core` itself.
    public static func stable(core: String, home: String) -> String {
        let link = URL(fileURLWithPath: home).appendingPathComponent(".local/bin/kalino")
        let same = link.resolvingSymlinksInPath().path == URL(fileURLWithPath: core).resolvingSymlinksInPath().path
        return FileManager.default.isExecutableFile(atPath: link.path) && same ? link.path : core
    }

    /// Whether the agent at `agent` came with an install of Kalino, the program of the app the install carries (the
    /// installer's, with its record beside the app; or a wheel's, in its share/kalino), and so may put the app in
    /// place; a build of one's own does not.
    public static func installed(agent: String) -> Bool {
        guard let folder = App.bundle(of: agent)?.deletingLastPathComponent() else {
            return false
        }
        return FileManager.default.fileExists(atPath: folder.appendingPathComponent(record).path)
            || folder.path.hasSuffix("/share/kalino")
    }
}

/// What this Mac keeps of Kalino.app beside it (placed.json in Kalino's folder, Folder.kalino): where the app lives,
/// so a later version replaces it there, and the core it runs. Written by the app as it starts and by Placing. An
/// earlier version kept it in ~/Library/Application Support/Kalino (`old`): read from there while Kalino's folder has
/// none, and removed from there once it is written in Kalino's folder.
public struct Placed: Codable, Equatable {
    public var app: String
    public var core: String

    /// The name of its file, in either folder.
    public static let file = "placed.json"

    public init(app: String, core: String) {
        (self.app, self.core) = (app, core)
    }

    /// The folder an earlier version kept it in, in `home`.
    public static func old(home: String) -> URL {
        URL(fileURLWithPath: home).appendingPathComponent("Library/Application Support/Kalino", isDirectory: true)
    }

    /// What has been kept, for the user's home `home` in the environment `environment`: in Kalino's folder, else, where
    /// that has none, in the earlier version's; nil for nothing (or what cannot be read).
    public static func read(home: String, environment: [String: String]) -> Placed? {
        [Folder.kalino(home: home, environment: environment), old(home: home)].lazy
            .compactMap { try? Data(contentsOf: $0.appendingPathComponent(file)) }.first
            .flatMap { try? JSONDecoder().decode(Placed.self, from: $0) }
    }

    /// Keep it in Kalino's folder (made readable by the user alone when missing), in place of what was there; then
    /// what an earlier version kept is removed: its file, and its folder when that leaves it empty.
    public func write(home: String, environment: [String: String]) throws {
        let fm = FileManager.default
        let folder = Folder.kalino(home: home, environment: environment), old = Placed.old(home: home)
        try fm.createDirectory(at: folder, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
        try JSONEncoder().encode(self).write(to: folder.appendingPathComponent(Placed.file), options: .atomic)
        guard old.standardizedFileURL.path != folder.standardizedFileURL.path else {
            return                                          // KALINO_HOME names the earlier folder itself
        }
        // the one file, then the folder only when that left it empty: nothing else of it goes
        _ = unlink(old.appendingPathComponent(Placed.file).path)
        _ = rmdir(old.path)
    }
}
