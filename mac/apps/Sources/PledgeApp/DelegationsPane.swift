import AppFrame
import PledgeModel
import SocketClient
import SwiftUI

struct DelegationsPane: View {
    @ObservedObject var model: PledgeViewModel
    @State private var withdrawing: Delegation? = nil

    init(model: PledgeViewModel) { self.model = model }

    var body: some View {
        VStack(alignment: .leading) {
            if let asOf = model.snapshot.brokerAsOf {
                FieldRow("Broker as of", asOf)
                    .padding([.top, .horizontal])
            }
            list
        }
        .alert("Withdraw this delegation?", isPresented: asking, presenting: withdrawing) { delegation in
            Button("Withdraw", role: .destructive) { model.perform(.withdraw(delegation.delegation)) }
            Button("Cancel", role: .cancel) {}
        } message: { delegation in
            Text(verbatim: "The agent of \(delegation.delegation.shown) can ask for nothing more. This cannot be undone.")
        }
    }

    @ViewBuilder
    private var list: some View {
        if let why = model.snapshot.missing("agents.list") {
            EmptyNote(why)
        } else if model.snapshot.delegations.isEmpty {
            EmptyNote("No delegations")
        } else {
            List(model.snapshot.delegations) { delegation in
                DelegationRow(delegation: delegation, canWithdraw: model.snapshot.can("agents.withdraw")) {
                    withdrawing = delegation
                }
            }
        }
    }

    private var asking: Binding<Bool> {
        Binding(get: { withdrawing != nil }, set: { if !$0 { withdrawing = nil } })
    }
}

private struct DelegationRow: View {
    let delegation: Delegation
    let canWithdraw: Bool
    let withdraw: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            DelegationGrant(delegation: delegation)
            DelegationStanding(delegation: delegation)
            if delegation.state == .active && canWithdraw {
                Button("Withdraw", action: withdraw)
            }
        }
        .padding(.vertical, 4)
    }
}

/// What was granted.
private struct DelegationGrant: View {
    let delegation: Delegation

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            FieldRow("Agent", delegation.delegation)
            FieldRow("Person", delegation.person)
            lines("Group", delegation.groups)
            lines("Service", delegation.services)
            lines("Narrowed", delegation.narrowings)
            FieldRow("Automatic", delegation.automatic.words)
            FieldRow("Asks up to", delegation.ask.words)
        }
    }

    private func lines(_ label: String, _ values: [Outside]) -> some View {
        ForEach(Array(values.enumerated()), id: \.offset) { item in
            FieldRow(label, item.element)
        }
    }
}

/// How it stands.
private struct DelegationStanding: View {
    let delegation: Delegation

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            FieldRow("State", Outside(Words.state(delegation.state)))
            if let until = delegation.validUntil {
                FieldRow("Valid until", until)
            }
            if let asked = delegation.lastAsked {
                FieldRow("Last asked", asked)
            }
            if let at = delegation.withdrawnAt {
                FieldRow("Withdrawn", at)
            }
            if let broker = delegation.broker {
                FieldRow("Broker", broker)
            }
            if delegation.issueAgain {
                FieldRow("Note", Outside("issued by an earlier pledge: it must be issued again"))
            }
            if delegation.changedOutside {
                FieldRow("Note", Outside("its entry was changed outside pledge: it is refused"))
            }
        }
    }
}
