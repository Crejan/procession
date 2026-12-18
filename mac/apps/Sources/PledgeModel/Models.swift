import Foundation
import SocketClient

// What `status`, `keys.list`, `programs.list` and `agents.list` answer. A reader takes the members it knows: a newer
// pledge may add members and values, and a value this app does not know is kept as it is, never guessed. What a list
// names an item by must be there.

private func outside(_ value: JSONValue) -> Outside? { value.string.map(Outside.init) }

/// What `status.protocol` says this peer can do with this pledge (requirement 9 of the apps' record).
public struct PledgeAbility: Equatable, Sendable {
    public let schemaVersion: Int64
    public let commands: Set<String>
    public let events: Bool

    init(_ value: JSONValue) {
        schemaVersion = value["schema_version"].int ?? 0
        commands = Set((value["commands"].array ?? []).compactMap { $0.string })
        events = value["events"].bool ?? false
    }

    public func can(_ command: String) -> Bool { commands.contains(command) }
}

public struct PledgeStatus: Equatable, Sendable {
    public let version: Outside
    public let release: Outside?
    public let commit: Outside?
    public let person: Outside?
    public let site: Outside?
    /// Set by a pledge of the development form: its own words that it protects nothing.
    public let protectsNothing: Outside?
    public let pinNotice: Outside?
    /// `nil` where no broker is configured.
    public let brokerConnected: Bool?
    public let ability: PledgeAbility
    /// What pledge was set up for as to the VPN; `nil` where the bundle names none. The event `vpn` replaces it whole.
    public var vpn: VpnStatus?

    public init(_ data: JSONValue) throws {
        guard let version = outside(data["version"]) else { throw PledgeError.badAnswer("status without version") }
        self.version = version
        release = outside(data["release"])
        commit = outside(data["commit"])
        person = outside(data["person"])
        site = outside(data["site"])
        protectsNothing = outside(data["protects_nothing"])
        pinNotice = outside(data["pin_notice"])
        brokerConnected = data["broker"].isNull ? nil : (data["broker"]["connected"].bool ?? false)
        ability = PledgeAbility(data["protocol"])
        vpn = VpnStatus(data["vpn"])
    }
}

/// Who performs the presence check of a key at each use.
public enum PresenceBy: Equatable, Sendable {
    case key
    case pledge
    case nobody
    case other(String)

    init(_ word: String?) {
        switch word {
        case "key": self = .key
        case "pledge": self = .pledge
        case "none": self = .nobody
        default: self = .other(word ?? "")
        }
    }
}

public struct PledgeKey: Identifiable, Equatable, Sendable {
    public let fingerprint: Outside
    public let purpose: Outside
    public let publicLine: Outside
    public let created: Outside
    public let program: Outside?
    public let use: Outside?
    public let presence: PresenceBy
    public let ended: Bool
    /// Whether pledge made it. Only an explicit `true` counts.
    public let own: Bool

    public var id: String { fingerprint.raw }

    init(_ value: JSONValue) throws {
        guard let fingerprint = outside(value["fingerprint"]) else {
            throw PledgeError.badAnswer("a key without fingerprint")
        }
        self.fingerprint = fingerprint
        purpose = outside(value["purpose"]) ?? Outside("unknown")
        publicLine = outside(value["public"]) ?? Outside("")
        created = outside(value["created"]) ?? Outside("")
        program = outside(value["program"])
        use = outside(value["use"])
        presence = PresenceBy(value["presence_by"].string)
        ended = value["ended"].bool ?? false
        own = value["own"].bool ?? false
    }

    public static func list(_ data: JSONValue) throws -> [PledgeKey] {
        guard let keys = data["keys"].array else { throw PledgeError.badAnswer("keys.list without keys") }
        return try keys.map(PledgeKey.init)
    }
}

public enum ProgramStanding: Equatable, Sendable {
    case admitted
    case blocked
    case other(String)
}

public struct ProgramRule: Identifiable, Equatable, Sendable {
    public let program: Outside
    public let standing: ProgramStanding

    public var id: String { program.raw }

    init(_ value: JSONValue) throws {
        guard let program = outside(value["program"]) else { throw PledgeError.badAnswer("a rule without program") }
        self.program = program
        switch value["state"].string {
        case "admitted": standing = .admitted
        case "blocked": standing = .blocked
        case let word: standing = .other(word ?? "")
        }
    }

    public static func list(_ data: JSONValue) throws -> [ProgramRule] {
        guard let programs = data["programs"].array else {
            throw PledgeError.badAnswer("programs.list without programs")
        }
        return try programs.map(ProgramRule.init)
    }
}

public enum DelegationState: Equatable, Sendable {
    case active
    case ended
    case withdrawn
    case other(String)
}

/// A ceiling's three words, as pledge writes them.
public struct Ceiling: Equatable, Sendable {
    public let words: Outside

    init(_ value: JSONValue) {
        words = Outside(
            ["exposure", "damage", "disruption"].map { value[$0].string ?? "?" }.joined(separator: ", "))
    }
}

public struct Delegation: Identifiable, Equatable, Sendable {
    public let delegation: Outside
    public let person: Outside
    public let groups: [Outside]
    /// `name@host`, one per service the delegation is for.
    public let services: [Outside]
    /// `action position = value (name@host)`, one per narrowing.
    public let narrowings: [Outside]
    public let automatic: Ceiling
    public let ask: Ceiling
    public let validUntil: Outside?
    public let lastAsked: Outside?
    public let withdrawnAt: Outside?
    public let state: DelegationState
    /// An earlier pledge issued it: it must be issued again.
    public let issueAgain: Bool
    /// The entry was found changed outside pledge.
    public let changedOutside: Bool
    /// pledge's words on whether the broker holds the withdrawal.
    public let broker: Outside?

    public var id: String { delegation.raw }

    init(_ value: JSONValue) throws {
        guard let delegation = outside(value["delegation"]) else {
            throw PledgeError.badAnswer("a delegation without its identifier")
        }
        self.delegation = delegation
        person = outside(value["person"]) ?? Outside("")
        groups = (value["groups"].array ?? []).compactMap(outside)
        services = (value["services"].array ?? []).map { service in
            Outside("\(service["name"].string ?? "?")@\(service["host"].string ?? "?")")
        }
        narrowings = (value["narrowings"].array ?? []).map { one in
            let text = { (name: String) in one[name].string ?? "?" }
            let relation = one["form"].string == "pattern" ? "matches" : "="
            return Outside(
                "\(text("action")) \(text("position")) \(relation) \(text("value")) (\(text("name"))@\(text("host")))")
        }
        automatic = Ceiling(value["automatic"])
        ask = Ceiling(value["ask"])
        validUntil = outside(value["valid_until"])
        lastAsked = outside(value["last_asked"])
        withdrawnAt = outside(value["withdrawn"])
        switch value["state"].string {
        case "active": state = .active
        case "ended": state = .ended
        case "withdrawn": state = .withdrawn
        case let word: state = .other(word ?? "")
        }
        issueAgain = value["issue_again"].bool ?? false
        changedOutside = value["changed_outside"].bool ?? false
        broker = outside(value["broker"])
    }
}

/// One page of `agents.list`.
public struct DelegationPage: Equatable, Sendable {
    public let delegations: [Delegation]
    public let more: Bool
    public let brokerAsOf: Outside?

    public init(_ data: JSONValue) throws {
        guard let list = data["delegations"].array else {
            throw PledgeError.badAnswer("agents.list without delegations")
        }
        delegations = try list.map(Delegation.init)
        more = data["more"].bool ?? false
        brokerAsOf = outside(data["broker_as_of"])
    }
}
