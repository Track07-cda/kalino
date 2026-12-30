import Foundation

/// The browser's answer to a sign-in the core started (POST /signin {"url", "port", "path"}): the page opens in the
/// user's browser on this machine and its answer comes back to a listener here, on 127.0.0.1:port, wherever the core
/// runs; it goes on to the core through the inbox as {"kind": "signin", "query": {...}}. One sign-in at a time; the
/// listener is open until the answer comes or `wait` seconds have gone by, so the port is free again after.
final class SignInCatch {
    static let wait = 600.0
    static let freed = 1.0                       // seconds a port the last listener held may take to be free
    /// The page the browser shows once it has answered, in the language Kalino speaks now.
    static var page: String {
        "<!doctype html><meta charset=utf-8><title>Kalino</title><p style='font:16px -apple-system,sans-serif;margin:3em'>"
            + Lang.tr("Sign-in complete. You can close this page.") + "</p>"
    }
    private let lock = NSLock()
    private var server: HTTPServer?
    private var round = 0
    private var answered = 0                     // the last round whose answer went to the core

    /// Listen for the answer on `port` at `path`, in place of a sign-in still waiting.
    func listen(port: UInt16, path: String, inbox: Inbox) throws {
        lock.lock()
        defer { lock.unlock() }
        server?.stop()
        server = nil
        round += 1
        let mine = round
        let made = { HTTPServer(port: port, token: "") { [weak self] req in
            guard req.method == "GET", req.path == path else {
                return .json(["ok": false, "error": "not found"], status: 404)
            }
            if self?.first(mine) == true {               // the browser asking again (a reload) sends nothing more
                inbox.post(["kind": "signin", "query": req.query])
            }
            self?.end(mine, after: 0.5)                  // its page goes out first
            return .bytes(contentType: "text/html; charset=utf-8", Array(SignInCatch.page.utf8))
        } }
        // the listener just stopped lets the port go within moments: until then binding it fails, and a second Sign in
        // was needed (12-29), so it is tried again for a while, as the other agents do (crates/agent's sign_in.rs)
        let began = Date()
        var s = made()
        while true {
            do {
                try s.listen()
                break
            } catch {
                guard Date().timeIntervalSince(began) < SignInCatch.freed else {
                    throw error
                }
                Thread.sleep(forTimeInterval: 0.05)
                s = made()
            }
        }
        s.start()
        server = s
        end(mine, after: SignInCatch.wait)
    }

    /// Whether this is sign-in `n`'s first answer.
    private func first(_ n: Int) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        guard answered != n else {
            return false
        }
        answered = n
        return true
    }

    /// Close sign-in `n`'s listener after `after` seconds, if it is still the one open.
    private func end(_ n: Int, after: Double) {
        DispatchQueue.global().asyncAfter(deadline: .now() + after) { [weak self] in
            guard let self else {
                return
            }
            lock.lock()
            defer { lock.unlock() }
            if round == n {
                server?.stop()
                server = nil
            }
        }
    }
}
