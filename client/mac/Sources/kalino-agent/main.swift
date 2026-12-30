// kalino-agent: the Mac's hands and eyes for the Kalino core, a small HTTP server on the loopback address.
//
//     kalino-agent [--port 28765] [--token-file PATH | --token T | --no-token] [--fake] [--check]
//                   [--draw FILE] [--apps] [--app] [--place-app [--core PATH] [--into DIR]]
//
// --check prints which permissions are missing and exits (1 when any is). --apps prints the apps the agent names to
// the recognizer (a JSON list, in the user's language) and exits. --draw draws what the agent shows itself into PNGs
// named after FILE (the menu's status card, the mark, the menu bar and the overlay: Sample) and exits, to see how they
// look. --fake serves a stand-in desktop
// (KalinoCore.FakeDesktop), the only one a Linux build has. The token guards the port: any program on the Mac could
// otherwise move the mouse through it. Without --token, a token is read from the token file, made there (mode 600)
// the first time. Started with KALINO_PARENT=<pid> in its environment (kalino start does), it ends when that
// process does. As the app (--app, or opened as Kalino.app: App.wanted) it is the one the user opened: it takes a port
// of its own, shows its window, and runs the core as its child (`kalino start --agent URL --agent-token-file FILE`,
// App.core names which), starting it again when it ends and stopping it before the app quits. --place-app puts the
// Kalino.app this program is the program of where Kalino.app lives on this Mac (or in DIR, a check), unchanged, to run
// the core beside it (or PATH), says so, and exits (Placing: the installer runs it, and the agent itself at its start
// in a terminal).
import Foundation
import KalinoCore
#if os(macOS)
import KalinoMac
#endif

func fail(_ why: String) -> Never {
    FileHandle.standardError.write(Data((why + "\n").utf8))
    exit(2)
}

var port: UInt16 = 28765                  // the core's AGENT_PORT (crates/base/src/places.rs)
var token: String?
var tokenFile = Folder.kalino(home: FileManager.default.homeDirectoryForCurrentUser.path,
                              environment: ProcessInfo.processInfo.environment)
    .appendingPathComponent(Folder.token).path   // where the core looks for it (agent_token, crates/wire/src/folder.rs)
var fake = false
var check = false
var drawing: String?
var apps = false
var shortcuts = false
var portGiven = false
var placeApp = false
var placeCore: String?
var placeInto: String?
var args = CommandLine.arguments.dropFirst().makeIterator()
while let a = args.next() {
    switch a {
    case "--port":
        guard let v = args.next(), let p = UInt16(v) else { fail("--port needs a number") }
        port = p
        portGiven = true
    case "--token":
        guard let v = args.next(), !v.isEmpty else { fail("--token needs a value") }
        token = v
    case "--no-token":
        token = ""
    case "--token-file":
        guard let v = args.next() else { fail("--token-file needs a path") }
        tokenFile = v
    case "--fake":
        fake = true
    case "--check":
        check = true
    case "--shortcuts":                     // the user's own shortcuts as /health tells them (UserShortcuts.told)
        shortcuts = true
    case "--apps":
        apps = true
    case "--draw":
        guard let v = args.next() else { fail("--draw needs a file") }
        drawing = v
    case "--app":                           // the app the user opened (App.wanted reads it)
        break
    case "--place-app":
        placeApp = true
    case "--core":
        guard let v = args.next(), !v.isEmpty else { fail("--core needs a path") }
        placeCore = v
    case "--into":
        guard let v = args.next(), !v.isEmpty else { fail("--into needs a folder") }
        placeInto = v
    case "-h", "--help":
        print("kalino-agent [--port 28765] [--token-file PATH | --token T | --no-token] [--fake] [--check] "
              + "[--draw FILE] [--apps] [--app] [--place-app [--core PATH] [--into DIR]]")
        exit(0)
    default:
        if a.hasPrefix("-psn_") {           // the process serial number an older Finder gives an app it opens
            continue
        }
        fail("unknown argument \(a)")
    }
}

/// The token from the file, or a new one written there that only this user can read.
func readOrMakeToken(_ path: String) -> String {
    if let t = try? String(contentsOfFile: path, encoding: .utf8).trimmingCharacters(in: .whitespacesAndNewlines),
       !t.isEmpty {
        return t
    }
    var bytes = [UInt8](repeating: 0, count: 24)
    for i in bytes.indices {
        bytes[i] = UInt8.random(in: 0...255)
    }
    let t = bytes.map { String(format: "%02x", $0) }.joined()
    let url = URL(fileURLWithPath: path)
    try? FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true,
                                             attributes: [.posixPermissions: 0o700])
    guard FileManager.default.createFile(atPath: path, contents: Data((t + "\n").utf8),
                                         attributes: [.posixPermissions: 0o600]) else {
        fail("cannot write the token to \(path)")
    }
    return t
}

#if os(macOS)
if check {
    exit(Permissions.report() ? 0 : 1)
}
if placeApp {
    let program = Bundle.main.executablePath ?? CommandLine.arguments[0]
    let install = App.bundle(of: program)?.deletingLastPathComponent() ?? URL(fileURLWithPath: program)
        .deletingLastPathComponent()
    do {
        let line = try Placing.place(agent: program, core: placeCore ?? install.appendingPathComponent("kalino").path,
                                     into: placeInto.map { URL(fileURLWithPath: $0) }, register: placeInto == nil)
        if let line {
            print(line)
        }
        exit(0)
    } catch {
        fail("Kalino.app was not put in place: \(error)")
    }
}
if shortcuts {
    let told = (try? JSONSerialization.data(withJSONObject: MacDesktop.shortcutsTold())) ?? Data("[]".utf8)
    print(String(decoding: told, as: UTF8.self))
    exit(0)
}
if apps {
    let names = (try? JSONSerialization.data(withJSONObject: MacDesktop.dock())) ?? Data("[]".utf8)
    print(String(decoding: names, as: UTF8.self))
    exit(0)
}
if let drawing {
    do {
        try Sample.draw(to: drawing)
        exit(0)
    } catch {
        fail("cannot draw the pictures: \(error)")
    }
}
#else
if check || drawing != nil || apps || placeApp {
    fail("--check, --draw, --apps and --place-app are for a Mac")
}
if !fake {
    fail("this build has no Mac desktop: run it with --fake")
}
#endif

#if os(macOS)
let asApp = !fake && App.wanted(arguments: CommandLine.arguments, environment: ProcessInfo.processInfo.environment,
                                bundled: Bundle.main.bundleURL.pathExtension == "app")
#else
let asApp = false
#endif
if asApp && !portGiven {
    port = 0                                // a port of its own, which the core is told
}
let secret = asApp ? readOrMakeToken(tokenFile) : token ?? readOrMakeToken(tokenFile)   // the core reads the file
let desktop: Desktop
#if os(macOS)
desktop = fake ? FakeDesktop() as Desktop : MacDesktop()
#else
desktop = FakeDesktop()
#endif
let agent = Agent(desktop: desktop)
let server = HTTPServer(port: port, token: secret, handler: agent.handle)
var listening: UInt16 = 0
do {
    let got = try server.listen()
    listening = got
    print("kalino-agent \(Agent.version) on 127.0.0.1:\(got)\(fake ? " (fake desktop)" : "")"
          + (secret.isEmpty ? ", no token" : token == nil ? ", token in \(tokenFile)" : ""))
    fflush(stdout)
} catch {
    fail("\(error) (another port: --port N, and the same port in the core's --computer URL)")
}
#if os(macOS)
/// Started by kalino start: gone with it, however it ends (the core names itself in KALINO_PARENT). The Mac's desktop
/// ends as the app quits, so its recordings stop and the pages' controls are handed back (Ending), within 3 s.
let parentWatch: DispatchSourceProcess? = ProcessInfo.processInfo.environment["KALINO_PARENT"]
    .flatMap { pid_t($0) }.flatMap { parent in
        guard parent > 1 else { return nil }
        let source = DispatchSource.makeProcessSource(identifier: parent, eventMask: .exit, queue: .global())
        source.setEventHandler {
            if desktop is MacDesktop {
                Ending.now(within: 3)
            } else {
                exit(0)
            }
        }
        source.resume()
        if getppid() != parent {                    // gone before the watch began
            exit(0)
        }
        return source
    }
if let mac = desktop as? MacDesktop {
    let start = asApp ? App.Start(url: "http://127.0.0.1:\(listening)", tokenFile: tokenFile,
                                  environment: ProcessInfo.processInfo.environment) : nil
    mac.run(agent: agent, server: server, app: start)   // AppKit's loop on the main thread: overlay, Esc, the hand
}
#endif
server.serveForever()
