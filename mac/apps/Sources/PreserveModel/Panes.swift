/// One entry of the window's side bar.
public struct PreservePane: Equatable, Sendable {
    public let id: String
    public let title: String
    public let symbol: String
}

/// What the window's side bar lists and which pane the first connection opens. The side bar is no function of what
/// preserve says: the window is drawn with its panes before the first state and keeps them whatever the state does.
public enum PreservePanes {
    private static let all = [
        PreservePane(id: "backup", title: "Backup", symbol: "externaldrive"),
        PreservePane(id: "sources", title: "What is backed up", symbol: "folder"),
        PreservePane(id: "snapshots", title: "Snapshots", symbol: "clock.arrow.circlepath"),
        PreservePane(id: "jobs", title: "Jobs", symbol: "list.bullet.rectangle"),
        PreservePane(id: "repository", title: "Repository", symbol: "wrench.and.screwdriver"),
        PreservePane(id: "setup", title: "Setup", symbol: "checklist"),
    ]

    public static func listed(for state: PreserveState) -> [PreservePane] { all }

    /// The pane the first connection chooses: Setup where preserve is connected and nothing is declared to be backed up.
    public static func opening(for state: PreserveState) -> String? {
        state.link == .connected && state.status?.pairs.isEmpty == true ? "setup" : nil
    }
}
