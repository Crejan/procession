import AppFrame
import PreserveModel
import SocketClient
import SwiftUI

/// When this Mac backs up: how long after the last backup the next is due, how long it waits for a quiet moment, and
/// whether it needs external power. The app offers the values preserve takes (`settings.bounds`) and checks nothing
/// itself: preserve's refusal is the check, shown in its words. A schedule that `p-reserve.toml` declares is shown and
/// not offered for change; the network and the repository's answer hold a run as the site has it, and are not the
/// person's.
struct ScheduleSection: View {
    @ObservedObject var model: PreserveViewModel
    let schedule: PreserveSettings.Schedule
    let bounds: PreserveSettings.Bounds
    @State private var every: Int64 = 0
    @State private var maxAge: Int64 = 0
    @State private var idleFor: Int64 = 0
    @State private var externalPower = false
    @State private var edited = false
    @State private var loaded = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: "When").font(.headline)
            Line(Words.scheduleFrom(schedule.from)).foregroundColor(.secondary)
            if schedule.from == "file" {
                ForEach(Array(Words.schedule(schedule).enumerated()), id: \.offset) { line in
                    Line(line.element)
                }
            } else {
                picks
                if edited && loaded != schedule.revision {
                    Line("The schedule changed elsewhere since you started. Saving will be refused until you read it again.")
                        .foregroundColor(.orange)
                }
                if schedule.clamped {
                    Line(Words.schedule(schedule).last ?? "").foregroundColor(.orange)
                }
                HStack {
                    Button("Save") {
                        model.session.setSchedule(
                            every: every, maxAge: maxAge, idleFor: idleFor, externalPower: externalPower)
                        edited = false
                    }
                    .disabled(!edited)
                    Button("Read again") {
                        edited = false
                        read()
                    }
                    if schedule.from == "person" {
                        Button("Use the standard schedule") {
                            model.session.resetSchedule()
                            edited = false
                        }
                    }
                }
            }
        }
        .padding()
        .frame(maxWidth: .infinity, alignment: .leading)
        .onAppear { read() }
        .onChange(of: schedule.revision) { _ in read() }
    }

    @ViewBuilder
    private var picks: some View {
        Picker("Time between backups", selection: pick($every)) {
            ForEach(ScheduleChoices.every(bounds, now: every), id: \.self) { value in
                Text(verbatim: Words.interval(value)).tag(value)
            }
        }
        Picker("Longest wait for a quiet moment", selection: pick($maxAge)) {
            ForEach(ScheduleChoices.maxAge(bounds, every: every, now: maxAge), id: \.self) { value in
                Text(verbatim: Words.interval(value)).tag(value)
            }
        }
        Picker("Quiet moment: no use of the Mac for", selection: pick($idleFor)) {
            ForEach(ScheduleChoices.idleFor(bounds, now: idleFor), id: \.self) { value in
                Text(verbatim: value == 0 ? "no wait" : Words.interval(value)).tag(value)
            }
        }
        Toggle("Only on external power", isOn: Binding(get: { externalPower }, set: { externalPower = $0; edited = true }))
        Line("The network and the repository have to answer too; your site sets that.").foregroundColor(.secondary)
    }

    /// A pick that is the person's edit; a longer time between backups lifts the longest wait with it.
    private func pick(_ value: Binding<Int64>) -> Binding<Int64> {
        Binding(
            get: { value.wrappedValue },
            set: {
                value.wrappedValue = $0
                if maxAge < every { maxAge = every }
                edited = true
            })
    }

    private func read() {
        guard !edited else { return }
        every = schedule.every
        maxAge = schedule.maxAge
        idleFor = schedule.idleFor
        externalPower = schedule.externalPower
        loaded = schedule.revision
    }
}
