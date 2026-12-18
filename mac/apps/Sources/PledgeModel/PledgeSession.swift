import Foundation
import SocketClient

/// Which parts of the state a change makes old.
public struct Stale: OptionSet, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }

    public static let status = Stale(rawValue: 1)
    public static let keys = Stale(rawValue: 2)
    public static let programs = Stale(rawValue: 4)
    public static let delegations = Stale(rawValue: 8)
    public static let all: Stale = [.status, .keys, .programs, .delegations]

    /// What to read again after `entry` was written. An event this app does not know makes everything old.
    public static func after(_ entry: RecordEntry) -> Stale {
        switch entry.type {
        case "signing-request": return []
        // A request of an agent changes when its delegation was last asked.
        case "request", "received": return [.delegations]
        case "event": break
        default: return .all
        }
        let name = entry.event ?? ""
        if name.hasPrefix("key-") || name.hasPrefix("vpn-") { return [.status, .keys] }
        if name.hasPrefix("program-") { return [.status, .programs] }
        if name.hasPrefix("delegation-") || name == "issuing-refused" || name == "agent-muted" {
            return [.status, .delegations]
        }
        return .all
    }
}

/// What the app can ask pledge to change. Nothing here approves anything: what widens keeps pledge's own check.
public enum PledgeAction: Equatable, Sendable {
    case createSharedKey
    case retireKey(Outside)
    case admit(Outside)
    case block(Outside)
    case forget(Outside)
    case withdraw(Outside)
    /// `file` is the certificate file the person picked, as base64 (`VpnCertificateFile`).
    case takeVpnCertificate(file: String)
    case openVpnProfile
    case retireVpn

    public var command: String {
        switch self {
        case .createSharedKey: return "keys.create"
        case .retireKey: return "keys.retire"
        case .admit: return "programs.admit"
        case .block: return "programs.block"
        case .forget: return "programs.forget"
        case .withdraw: return "agents.withdraw"
        case .takeVpnCertificate: return "vpn.certificate"
        case .openVpnProfile: return "vpn.profile"
        case .retireVpn: return "vpn.retire"
        }
    }

    /// How long the app waits for the answer. `vpn.certificate` and `vpn.profile` wait up to five minutes for the
    /// system's question about trusting the site's root, and `vpn.retire` for the person's presence.
    var wait: TimeInterval {
        switch self {
        case .takeVpnCertificate, .openVpnProfile, .retireVpn: return 330
        default: return PledgeControl.asksThePerson
        }
    }

    var arguments: [String: JSONValue] {
        switch self {
        case .createSharedKey: return ["purpose": .string("shared")]
        case .retireKey(let fingerprint): return ["fingerprint": .string(fingerprint.raw)]
        case .admit(let program): return ["program": .string(program.raw), "scope": .string("generally")]
        case .block(let program), .forget(let program): return ["program": .string(program.raw)]
        case .withdraw(let delegation): return ["delegation": .string(delegation.raw)]
        case .takeVpnCertificate(let file): return ["file": .string(file)]
        case .openVpnProfile, .retireVpn: return [:]
        }
    }

    /// The words for a code this action's command refused with, where the app has its own.
    func refusal(_ code: String) -> String? { VpnWords.refusal(command: command, code: code) }

    var stale: Stale {
        switch self {
        case .createSharedKey, .retireKey: return [.status, .keys]
        case .admit, .block, .forget: return [.status, .programs]
        case .withdraw: return [.status, .delegations]
        case .takeVpnCertificate, .openVpnProfile, .retireVpn: return [.status, .keys]
        }
    }

    public var words: String {
        switch self {
        case .createSharedKey: return "Make a shared key"
        case .retireKey(let fingerprint): return "Retire the key \(fingerprint.shown)"
        case .admit(let program): return "Admit \(program.shown)"
        case .block(let program): return "Block \(program.shown)"
        case .forget(let program): return "Forget the rule for \(program.shown)"
        case .withdraw(let delegation): return "Withdraw the delegation \(delegation.shown)"
        case .takeVpnCertificate: return "Take the VPN certificate"
        case .openVpnProfile: return "Open the VPN profile"
        case .retireVpn: return "Retire the VPN key"
        }
    }
}

/// Everything a view shows. Where pledge is not connected it is empty: nothing old is shown as the present state.
public struct PledgeSnapshot: Equatable, Sendable {
    public enum Link: Equatable, Sendable {
        case connecting
        case connected
        case down(PledgeError)
    }

    public var link: Link = .connecting
    public var status: PledgeStatus?
    public var keys: [PledgeKey] = []
    /// What `keys.list` says of the VPN key; `nil` where pledge holds none.
    public var vpnKey: VpnKey?
    /// What the app's own last call of the VPN told, which no later state says.
    public var vpnAfter: VpnAfter?
    public var programs: [ProgramRule] = []
    public var delegations: [Delegation] = []
    public var brokerAsOf: Outside?
    public var record = RecordBook()
    /// The commands pledge would not answer now, each with why.
    public var unread: [String: String] = [:]
    /// Actions not answered yet.
    public var waiting: [PledgeAction] = []
    public var lastFailure: String?

    public init() {}

    public func can(_ command: String) -> Bool { status?.ability.can(command) ?? false }

    /// Why what `command` lists is not there, where it is not: so that a list that was not given never reads as empty.
    public func missing(_ command: String) -> String? {
        if !can(command) { return "This pledge does not offer \(command) to the app." }
        return unread[command].map { "pledge did not give it: \($0)" }
    }
}

/// Keeps a snapshot of one pledge current (requirement 2 of the apps' record): it subscribes, reads the state, reads
/// again what an event makes old, and starts over when the connection ends.
public final class PledgeSession: @unchecked Sendable {
    private let control: PledgeControl
    private let window: Int
    private let retry: TimeInterval
    private let publish: @Sendable (PledgeSnapshot) -> Void

    private let lock = NSLock()
    private var snapshot = PledgeSnapshot()
    /// Counts the connections, so that a read started on an earlier one is not applied to a later one.
    private var generation = 0
    private var events: PledgeEvents?
    private var stopped = false
    private let wake = DispatchSemaphore(value: 0)
    /// All reading of the state happens here, so that an older answer never overwrites a newer one.
    private let reader = DispatchQueue(label: "de.c-it-work.procession.pledge.app.reader")
    private let outbox = DispatchQueue(label: "de.c-it-work.procession.pledge.app.outbox")

    /// `window` is how many entries of the record are read at once; `retry` how long until the next try.
    public init(
        socketPath: String, window: Int = 500, retry: TimeInterval = 3,
        publish: @escaping @Sendable (PledgeSnapshot) -> Void
    ) {
        control = PledgeControl(socketPath: socketPath)
        self.window = window
        self.retry = retry
        self.publish = publish
    }

    public func start() {
        let thread = Thread { [self] in run() }
        thread.name = "pledge session"
        thread.start()
    }

    public func stop() {
        locked {
            stopped = true
            events?.cut()
        }
        wake.signal()
    }

    /// Reads the state again now; where pledge is down, tries to connect now.
    public func refresh() {
        let (connected, current, startOver) = locked {
            (snapshot.link == .connected, generation, snapshot.unread["record"] != nil)
        }
        if connected && !startOver {
            reader.async { [self] in readAgain(.all, current) }
            return
        }
        // A record that was not given is read from the start of a new connection.
        if connected {
            locked { events?.cut() }
        }
        wake.signal()
    }

    public func perform(_ action: PledgeAction) {
        let current: Int? = locked {
            if snapshot.waiting.contains(action) { return nil }
            return generation
        }
        guard let current else { return }
        change {
            $0.waiting.append(action)
            $0.lastFailure = nil
        }
        DispatchQueue.global().async { [self] in
            var failure: String?
            var after: VpnAfter?
            do {
                // Most may wait for the person, in pledge's dialog or at the key holder.
                let answer = try control.call(action.command, action.arguments, within: action.wait)
                after = Self.vpnAfter(of: action, answer)
            } catch let error as PledgeError {
                failure = Words.failed(action, error)
            } catch {
                failure = "\(action.words): \(error)"
            }
            change {
                $0.waiting.removeAll { $0 == action }
                $0.lastFailure = failure
                if let after { $0.vpnAfter = after }
            }
            reader.async { [self] in readAgain(action.stale, current) }
        }
    }

    /// What a successful call of the VPN tells that no state says: whether the system listed the profile and trusts the
    /// site's root, or that the key is gone (and with it everything the row could show).
    static func vpnAfter(of action: PledgeAction, _ answer: JSONValue) -> VpnAfter? {
        switch action {
        case .takeVpnCertificate, .openVpnProfile:
            guard let opened = answer["opened"].bool, let trusted = answer["trusted"].bool else { return nil }
            return .handedOver(opened: opened, trusted: trusted)
        case .retireVpn:
            return .retired(site: answer["site"].string.map(Outside.init))
        default:
            return nil
        }
    }

    public func dismissFailure() { change { $0.lastFailure = nil } }

    /// Says why the app itself did not send something, for instance a file it will not read.
    public func report(_ failure: String) { change { $0.lastFailure = failure } }

    /// Reads the entries before the first one held.
    public func readOlderRecord() {
        let current = locked { generation }
        reader.async { [self] in
            let held = locked { snapshot.record }
            guard current == locked({ generation }), held.hasOlder, let first = held.first else { return }
            do {
                try fillRecord(after: RecordBook.after(last: first - 1, window: window), upTo: first - 1, current)
            } catch let error as PledgeError {
                change { $0.lastFailure = "Read older entries: \(Words.down(error))" }
            } catch {}
        }
    }

    // The thread of the session.

    private func run() {
        while !locked({ stopped }) {
            var ended = PledgeError.dropped
            do {
                try follow()
            } catch let error as PledgeError {
                ended = error
            } catch {
                ended = .badAnswer("\(error)")
            }
            locked {
                generation += 1
                events?.cut()
                events = nil
            }
            if locked({ stopped }) { return }
            change {
                var empty = PledgeSnapshot()
                empty.link = .down(ended)
                empty.waiting = $0.waiting
                empty.lastFailure = $0.lastFailure
                $0 = empty
            }
            _ = wake.wait(timeout: .now() + retry)
        }
    }

    /// One connection, from the first question until it ends.
    private func follow() throws {
        let status = try PledgeStatus(control.call("status"))
        guard status.ability.schemaVersion == PledgeControl.schemaVersion else {
            throw PledgeError.badAnswer("this pledge does not say what it can do in a form this app knows")
        }
        let current = locked {
            generation += 1
            return generation
        }
        change { $0.status = status }

        // Subscribed before the state is read: a change made in between comes as an event.
        var subscription: PledgeEvents?
        if status.ability.events && status.ability.can("events.subscribe") {
            subscription = try subscribe()
        }
        try reader.sync {
            try read(.all, current)
            if let subscription, status.ability.can("record") {
                try fillRecord(after: RecordBook.after(last: subscription.seq, window: window), upTo: nil, current)
            }
        }
        change { $0.link = .connected }

        guard var live = subscription else {
            while !locked({ stopped }) {
                _ = wake.wait(timeout: .now() + retry)
                try reader.sync { try read(.all, current) }
            }
            return
        }
        var stale = Stale()
        while let event = try live.next() {
            switch event {
            case .entry(let entry):
                if status.ability.can("record") {
                    var fits = true
                    change { fits = $0.record.take(entry) }
                    if !fits { try reader.sync { try fillMissing(current) } }
                }
                stale.formUnion(Stale.after(entry))
            case .vpn(let data):
                // The whole of `status.vpn`; the key's side is in `keys.list`.
                change { $0.status?.vpn = VpnStatus(data) }
                stale.formUnion(.keys)
            case .job, .unknown:
                stale = .all
            case .lost:
                // Subscribe again first, then read what is missing: nothing falls in between.
                live.cut()
                live = try subscribe()
                if status.ability.can("record") { try reader.sync { try fillMissing(current) } }
                stale = .all
            }
            // A burst of entries is read after once.
            if !live.hasMore && !stale.isEmpty {
                let what = stale
                stale = []
                reader.async { [self] in readAgain(what, current) }
            }
        }
    }

    private func subscribe() throws -> PledgeEvents {
        let subscription = try control.subscribe()
        locked {
            events = subscription
            if stopped { subscription.cut() }
        }
        return subscription
    }

    // Reading, on `reader`.

    /// `read`, where nobody takes the error: a connection that failed is cut, so that the session starts over.
    private func readAgain(_ what: Stale, _ current: Int) {
        do {
            try read(what, current)
        } catch {
            locked {
                if current == generation { events?.cut() }
            }
        }
    }

    private func read(_ what: Stale, _ current: Int) throws {
        guard current == locked({ generation }) else { return }
        guard let ability = locked({ snapshot.status?.ability }) else { return }
        var asked: [String] = []
        var unread: [String: String] = [:]
        // A list pledge will not give now is dropped and said to be missing; the rest goes on.
        func part<T>(_ wanted: Stale, _ command: String, _ body: () throws -> T) throws -> T? {
            guard what.contains(wanted), ability.can(command) else { return nil }
            asked.append(command)
            do {
                return try body()
            } catch PledgeError.refused(let code) {
                unread[command] = Words.code(code)
                return nil
            }
        }
        let status = try part(.status, "status") { try PledgeStatus(control.call("status")) }
        let keys = try part(.keys, "keys.list") {
            let data = try control.call("keys.list")
            return (try PledgeKey.list(data), VpnKey(data["vpn"]))
        }
        let programs = try part(.programs, "programs.list") { try ProgramRule.list(control.call("programs.list")) }
        let delegations = try part(.delegations, "agents.list") { try allDelegations() }
        change {
            guard current == generation else { return }
            for command in asked { $0.unread[command] = unread[command] }
            if let status { $0.status = status }
            if let keys {
                $0.keys = keys.0
                $0.vpnKey = keys.1
                // A key that is there again (a setup) is not retired any more.
                if keys.1 != nil, case .retired? = $0.vpnAfter { $0.vpnAfter = nil }
            }
            if let programs { $0.programs = programs }
            if let delegations {
                $0.delegations = delegations.0
                $0.brokerAsOf = delegations.1
            }
            // Nothing old is shown as the present.
            if unread["keys.list"] != nil {
                $0.keys = []
                $0.vpnKey = nil
            }
            if unread["programs.list"] != nil { $0.programs = [] }
            if unread["agents.list"] != nil {
                $0.delegations = []
                $0.brokerAsOf = nil
            }
        }
    }

    private func allDelegations() throws -> ([Delegation], Outside?) {
        var all: [Delegation] = []
        var asOf: Outside?
        var after = JSONValue.null
        while true {
            let page = try DelegationPage(control.call("agents.list", ["after": after]))
            if all.isEmpty { asOf = page.brokerAsOf }
            all += page.delegations
            guard page.more, let last = page.delegations.last else { return (all, asOf) }
            after = .string(last.delegation.raw)
        }
    }

    private func fillMissing(_ current: Int) throws {
        let last = locked { snapshot.record.last }
        try fillRecord(after: last ?? 0, upTo: nil, current)
    }

    /// Reads pages of the record after `after`, to its end or until the entry `upTo` is there.
    private func fillRecord(after: Int64, upTo: Int64?, _ current: Int) throws {
        var after = after
        var pages: [RecordPage] = []
        while true {
            let page: RecordPage
            do {
                page = try RecordPage(control.call("record", ["after": .int(after), "limit": .int(200)]))
            } catch PledgeError.refused(let code) {
                // Said, and the rest of the app goes on.
                change {
                    if current == generation { $0.unread["record"] = Words.code(code) }
                }
                return
            }
            pages.append(page)
            guard let next = page.next, next > after else { break }
            if let upTo, next >= upTo { break }
            after = next
        }
        change {
            guard current == generation else { return }
            $0.unread["record"] = nil
            // All pages at once: what is held never has a hole in it.
            for page in pages { $0.record.take(page) }
        }
    }

    // The snapshot.

    private func locked<T>(_ body: () throws -> T) rethrows -> T {
        lock.lock()
        defer { lock.unlock() }
        return try body()
    }

    private func change(_ body: (inout PledgeSnapshot) -> Void) {
        locked {
            let before = snapshot
            body(&snapshot)
            guard snapshot != before else { return }
            let copy = snapshot
            outbox.async { [publish] in publish(copy) }
        }
    }
}
