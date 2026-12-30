import Foundation

/// Kalino's folder on this Mac, where Kalino keeps its own files (the core's settings, keys and runs, the agent's
/// token, what this Mac keeps of Kalino.app, and the versions an installer put there, in versions/, unless the user
/// chose another folder for them): the folder KALINO_HOME names, when it is set and not empty, else .kalino in the
/// user's home. The core's rule is the one definition (crates/wire/src/folder.rs, kalino_for); Swift cannot read it,
/// and this is its copy, the only one Swift has.
public enum Folder {
    /// The variable that names Kalino's folder (VARIABLE).
    public static let variable = "KALINO_HOME"

    /// The agent's token, in Kalino's folder (TOKEN): the core reads it, and the agent on this Mac writes it.
    public static let token = "agent.token"

    /// Kalino's folder for the user whose home is `home`, in the environment `environment`.
    public static func kalino(home: String, environment: [String: String]) -> URL {
        if let named = environment[variable], !named.isEmpty {
            return URL(fileURLWithPath: named, isDirectory: true)
        }
        return URL(fileURLWithPath: home).appendingPathComponent(".kalino", isDirectory: true)
    }
}
