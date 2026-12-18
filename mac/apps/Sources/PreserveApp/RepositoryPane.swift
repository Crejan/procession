import AppFrame
import PreserveModel
import SocketClient
import SwiftUI

/// Keeping each target's repository in order, and how long snapshots are kept. When a check is due is the
/// configuration's, which preserve's socket does not carry.
struct RepositoryPane: View {
    @ObservedObject var model: PreserveViewModel

    var body: some View {
        VStack(spacing: 0) {
            if let settings = model.state.status?.settings, let retention = settings.retention {
                ScrollView { RetentionSection(model: model, retention: retention, bounds: settings.bounds) }
                    .frame(maxHeight: 360)
                Divider()
            }
            if let targets = model.state.status?.targetHealth, !targets.isEmpty {
                List(targets) { health in
                    TargetRow(model: model, health: health)
                }
            } else {
                EmptyNote("No target")
            }
        }
    }
}

private struct TargetRow: View {
    let model: PreserveViewModel
    let health: PreserveTargetHealth

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Line("\(health.target.shown): \(Words.level(health.level))")
                .font(.headline)
            ForEach(health.reasons, id: \.self) { reason in
                Line(Words.targetReason(reason))
            }
            task("Removing old snapshots", health.prune)
            task("Check", health.check)
            task("Restore test", health.verify)
            HStack {
                if model.state.can("prune") {
                    Button("Prune") { model.session.prune(health.target) }
                }
                if model.state.can("check") {
                    Button("Check") { model.session.check(health.target) }
                }
                if model.state.can("verify") {
                    Button("Test a restore") { model.session.verify(health.target) }
                }
            }
        }
        .padding(.vertical, 4)
    }

    @ViewBuilder
    private func task(_ name: String, _ task: PreserveTaskHealth?) -> some View {
        if let task {
            Line("\(name): \(Words.testResult(task.result)), \(when(task.at)). Last success: \(when(task.lastSuccess)).")
            if let cause = task.cause {
                Line(Words.cause(cause))
                    .foregroundColor(.secondary)
            }
        } else {
            Line("\(name): not recorded")
                .foregroundColor(.secondary)
        }
    }
}
