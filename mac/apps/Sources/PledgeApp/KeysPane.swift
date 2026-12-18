import AppFrame
import AppKit
import PledgeModel
import SocketClient
import SwiftUI

struct KeysPane: View {
    @ObservedObject var model: PledgeViewModel
    @State private var retiring: PledgeKey? = nil
    @State private var retiringVpn = false

    init(model: PledgeViewModel) { self.model = model }

    var body: some View {
        VStack(alignment: .leading) {
            if model.snapshot.can("keys.create") {
                Button("Make a shared key") { model.perform(.createSharedKey) }
                    .padding([.top, .horizontal])
            }
            vpnRow
            list
        }
        .alert("Retire the VPN key?", isPresented: $retiringVpn) {
            Button("Retire", role: .destructive) { model.perform(.retireVpn) }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text(verbatim: "pledge deletes the VPN key, with the certificate and the profile file it kept for it. This cannot be undone. pledge asks you before it does.")
        }
        .alert("Retire this key?", isPresented: asking, presenting: retiring) { key in
            Button("Retire", role: .destructive) { model.perform(.retireKey(key.fingerprint)) }
            Button("Cancel", role: .cancel) {}
        } message: { key in
            Text(verbatim: "pledge deletes \(key.fingerprint.shown). This cannot be undone. pledge asks you before it does.")
        }
    }

    /// The row "VPN": nothing where the bundle names none.
    @ViewBuilder
    private var vpnRow: some View {
        let snapshot = model.snapshot
        if let row = VpnRow.of(key: snapshot.vpnKey, status: snapshot.status?.vpn, after: snapshot.vpnAfter) {
            VpnRowView(
                row: row, can: { snapshot.can($0) },
                running: snapshot.waiting.contains { $0.command.hasPrefix("vpn.") },
                press: press)
        }
    }

    private func press(_ button: VpnButton) {
        switch button {
        case .retire: retiringVpn = true
        case .openProfile: model.perform(.openVpnProfile)
        case .takeCertificate: takeCertificate()
        }
    }

    /// One file, picked in the system's open panel and read here (at most 16 KiB); pledge checks it.
    private func takeCertificate() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        panel.message = "Choose the VPN certificate file the administrator returned"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        switch VpnCertificateFile.base64(path: url.path) {
        case .success(let file): model.perform(.takeVpnCertificate(file: file))
        case .failure(let failure): model.report(failure.words)
        }
    }

    @ViewBuilder
    private var list: some View {
        if let why = model.snapshot.missing("keys.list") {
            EmptyNote(why)
        } else if model.snapshot.keys.isEmpty {
            EmptyNote("No keys")
        } else {
            List(model.snapshot.keys) { key in
                KeyRow(key: key, canRetire: model.snapshot.can("keys.retire")) { retiring = key }
            }
        }
    }

    private var asking: Binding<Bool> {
        Binding(get: { retiring != nil }, set: { if !$0 { retiring = nil } })
    }
}

/// The row "VPN": the words of `VpnRow` and its one button, and a menu that retires the key where there is one. A call
/// that waits for the system's question about the site's root (up to five minutes) is shown as running: the window is
/// not held, and pledge's answer closes it.
private struct VpnRowView: View {
    let row: VpnRow
    let can: (String) -> Bool
    let running: Bool
    let press: (VpnButton) -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: "VPN")
                .foregroundColor(.secondary)
                .frame(width: 110, alignment: .trailing)
            VStack(alignment: .leading, spacing: 3) {
                ForEach(Array(row.lines.enumerated()), id: \.offset) { _, line in
                    Text(verbatim: line)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if running {
                    Text(verbatim: "Waiting for pledge. Where it asks you, answer there.")
                        .foregroundColor(.secondary)
                }
                HStack {
                    if let button = row.button, can(command(button)) {
                        Button(button.label) { press(button) }
                            .disabled(running)
                    }
                    if row.canRetire, row.button != .retire, can("vpn.retire") {
                        Menu("More") {
                            Button(VpnButton.retire.label) { press(.retire) }
                        }
                        .fixedSize()
                        .disabled(running)
                    }
                }
            }
        }
        .padding([.top, .horizontal])
        .padding(.bottom, 4)
    }

    private func command(_ button: VpnButton) -> String {
        switch button {
        case .retire: return "vpn.retire"
        case .takeCertificate: return "vpn.certificate"
        case .openProfile: return "vpn.profile"
        }
    }
}

private struct KeyRow: View {
    let key: PledgeKey
    let canRetire: Bool
    let retire: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            FieldRow("Purpose", key.purpose)
            FieldRow("Fingerprint", key.fingerprint)
            if let program = key.program {
                FieldRow("Program", program)
            }
            if let use = key.use {
                FieldRow("For", use)
            }
            FieldRow("Presence", Outside(Words.presence(key.presence)))
            FieldRow("Made", key.created)
            if key.ended {
                FieldRow("State", Outside("ended: the key holder no longer signs with it"))
            }
            if !key.own {
                FieldRow("State", Outside("not pledge's own: never used"))
            }
            HStack {
                // The escaped form: the same for every clean line, and never a second line where it is pasted.
                Button("Copy public key") { copy(key.publicLine.shown) }
                if canRetire {
                    Button("Retire", action: retire)
                }
            }
        }
        .padding(.vertical, 4)
    }

    private func copy(_ text: String) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }
}
