import AppFrame
import PreserveModel
import SocketClient
import SwiftUI

/// Each declared pair: how it stands, when it runs next, and backing it up.
struct BackupPane: View {
    @ObservedObject var model: PreserveViewModel

    var body: some View {
        VStack(spacing: 0) {
            if let settings = model.state.status?.settings, let schedule = settings.schedule {
                ScheduleSection(model: model, schedule: schedule, bounds: settings.bounds)
                Divider()
            }
            if let status = model.state.status, !status.sources.isEmpty, !status.pairs.isEmpty {
                List(status.pairs) { health in
                    PairRow(model: model, status: status, health: health)
                }
            } else {
                EmptyNote(Words.nothingDeclared)
            }
        }
    }
}

private struct PairRow: View {
    let model: PreserveViewModel
    let status: PreserveStatus
    let health: PreservePairHealth

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Line("\(health.pair.source.shown) to \(health.pair.target.shown)")
                .font(.headline)
            Line("\(Words.level(health.level)). \(Words.freshness(health.freshness)).")
            Line("Last success: \(when(health.lastSuccess))")
            if let outcome = health.lastOutcome {
                Line("Last run: \(Words.outcome(outcome))")
            }
            if let held = health.lastSnapshot {
                Line("The last backup holds \(held.files) files, \(size(held.bytes)).")
            }
            if health.unreadable > 0 {
                Line("Files that could not be read: \(health.unreadable)")
            }
            ForEach(Array(health.reasons.enumerated()), id: \.offset) { reason in
                Line(Words.reason(reason.element, held: health.lastSnapshot))
                    .foregroundColor(.secondary)
                // A backup of nothing is the person's own list of what is left out, or no folder: say where to look.
                if reason.element.word == "empty-snapshot", model.state.can("settings") {
                    Button("What is backed up") { model.pane = "sources" }
                }
            }
            if model.state.can("schedule"), let entry = status.schedule?.entry(health.pair) {
                Line(schedule(entry))
                    .foregroundColor(.secondary)
            }
            ForEach(running) { job in
                HStack {
                    Line("\(Words.jobState(job.state)): \(Words.jobKind(job.kind))")
                    if model.state.can("jobs") {
                        Button("Cancel") { model.session.cancel(job.id) }
                    }
                }
            }
            if model.state.can("backup") {
                Button("Back up now") { model.session.backUp(health.pair) }
            }
        }
        .padding(.vertical, 4)
    }

    private var running: [PreserveJob] {
        status.jobs.filter { !$0.isFinished && $0.source == health.pair.source && $0.target == health.pair.target }
    }

    private func schedule(_ entry: PreserveSchedule.Entry) -> String {
        switch entry.state {
        case "later": return "Next: \(when(entry.next))"
        case "running": return "Running now"
        case "deferred": return "Put off. " + entry.holds.map(Words.hold).joined(separator: ". ")
        default: return Words.jobState(entry.state)
        }
    }
}
