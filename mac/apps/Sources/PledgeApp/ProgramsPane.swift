import AppFrame
import PledgeModel
import SocketClient
import SwiftUI

struct ProgramsPane: View {
    @ObservedObject var model: PledgeViewModel

    var body: some View {
        if let why = model.snapshot.missing("programs.list") {
            EmptyNote(why)
        } else if model.snapshot.programs.isEmpty {
            EmptyNote("No program is admitted or blocked")
        } else {
            List(model.snapshot.programs) { rule in
                ProgramRow(model: model, rule: rule)
            }
        }
    }
}

private struct ProgramRow: View {
    @ObservedObject var model: PledgeViewModel
    let rule: ProgramRule

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            OutsideText(rule.program)
            Text(verbatim: Words.standing(rule.standing))
                .foregroundColor(.secondary)
            HStack {
                if rule.standing != .admitted && model.snapshot.can("programs.admit") {
                    Button("Admit") { model.perform(.admit(rule.program)) }
                }
                if rule.standing != .blocked && model.snapshot.can("programs.block") {
                    Button("Block") { model.perform(.block(rule.program)) }
                }
                if model.snapshot.can("programs.forget") {
                    Button("Forget") { model.perform(.forget(rule.program)) }
                }
            }
        }
        .padding(.vertical, 4)
    }
}
