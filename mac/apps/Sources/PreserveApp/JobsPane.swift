import AppFrame
import AppKit
import PreserveModel
import SocketClient
import SwiftUI

/// The running jobs and the last ones, the newest first. preserve does not say who asked for a job.
struct JobsPane: View {
    @ObservedObject var model: PreserveViewModel

    var body: some View {
        if let jobs = model.state.status?.jobs, !jobs.isEmpty {
            List(Array(jobs.reversed())) { job in
                JobRow(model: model, job: job)
            }
        } else {
            EmptyNote("No jobs")
        }
    }
}

struct JobRow: View {
    let model: PreserveViewModel
    let job: PreserveJob

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Line(title)
                .font(.headline)
            Line(standing)
            if let cause = job.cause {
                Line(Words.cause(cause))
                    .foregroundColor(.secondary)
            }
            ForEach(Array(counts.enumerated()), id: \.offset) { line in
                Line(line.element)
                    .foregroundColor(.secondary)
            }
            if let destination = model.state.destinations[job.id] {
                RestoreLine(job: job, destination: destination)
            }
            if !job.isFinished && model.state.can("jobs") {
                Button("Cancel") { model.session.cancel(job.id) }
            }
        }
        .padding(.vertical, 4)
    }

    private var title: String {
        let pair = job.source.map { "\($0.shown) to \(job.target.shown)" } ?? job.target.shown
        return "\(Words.jobKind(job.kind)): \(pair)"
    }

    private var standing: String {
        if job.isFinished {
            return "\(Words.ending(job)). Started \(when(job.started)), ended \(when(job.finished))."
        }
        return "\(Words.jobState(job.state)). Started \(when(job.started))."
    }

    private var counts: [String] {
        var lines: [String] = []
        if job.isFinished && (job.files > 0 || job.bytes > 0) {
            lines.append("Files: \(job.files), \(size(job.bytes))")
        }
        if job.unreadable > 0 { lines.append("Files that could not be read: \(job.unreadable)") }
        if let snapshot = job.snapshot { lines.append("Snapshot: \(snapshot.shown)") }
        if let found = job.repository { lines.append(Words.repository(found)) }
        if let forgotten = job.forgotten, let kept = job.kept {
            lines.append("Snapshots removed: \(forgotten), kept: \(kept)")
        }
        if let errors = job.errors, let warnings = job.warnings {
            lines.append("Errors: \(errors), warnings: \(warnings)")
        }
        if let result = job.result { lines.append("Restore test: \(Words.testResult(result))") }
        return lines
    }
}

/// A restore this app started: where it writes, and what is there when it ends.
struct RestoreLine: View {
    let job: PreserveJob
    let destination: String

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Line(words)
            if job.isFinished && job.outcome == "ok" {
                Button("Show in Finder") {
                    NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: destination)])
                }
            }
        }
    }

    private var words: String {
        let place = Outside(destination).shown
        if !job.isFinished { return "Writes to \(place)" }
        switch job.outcome {
        case "ok": return "Restored to \(place)"
        case "cancelled": return "Cancelled: no file was written. Folders already made at \(place) stay."
        default: return "The restore did not finish. What it wrote so far is still at \(place)."
        }
    }
}
