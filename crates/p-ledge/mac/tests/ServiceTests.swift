import Foundation

private let user: uid_t = 501

/// The other end of a connection of the service: what it was sent and whether it was cancelled.
private final class FakePeer: Peer, @unchecked Sendable {
    let user: uid_t
    private let lock = NSLock()
    private let came = DispatchSemaphore(value: 0)
    private var frames: [Data] = []
    private(set) var cancelled = false

    init(_ user: uid_t) { self.user = user }

    func send(_ frame: Data) {
        lock.lock()
        frames.append(frame)
        lock.unlock()
        came.signal()
    }

    func cancel() { cancelled = true }

    /// Whether nothing was sent that has not been read. A reply to a message is sent while the message is delivered, and
    /// a call's before its connection is let go: nothing is waited for.
    var silent: Bool { lock.withLock { frames.isEmpty } }

    /// The next reply; nil if none comes while the hang guard waits.
    func reply() -> Reply? {
        guard came.wait(timeout: .now() + hangGuard) == .success else { return nil }
        lock.lock()
        defer { lock.unlock() }
        return HolderProtocol.message(frame: frames.removeFirst()).flatMap { Reply(message: $0) }
    }
}

/// A service as XPC drives it, one event after the other.
private final class Rig {
    let holder = Stub()
    private(set) var finished = 0
    private(set) lazy var service = Service(holder, user: user) { [unowned self] in finished += 1 }

    func connection(user: uid_t = user) -> (FakePeer, Seat) {
        let peer = FakePeer(user)
        return (peer, service.seat(peer))
    }

    func send(_ request: Request, on seat: Seat) {
        service.delivered(HolderProtocol.frame(request.message), on: seat)
    }

    /// A connection that has agreed the version.
    func agreed() -> (FakePeer, Seat) {
        let (peer, seat) = connection()
        send(.version(1), on: seat)
        expectEqual(peer.reply(), .version(asks: true), "the version")
        return (peer, seat)
    }
}

private func sign(_ words: String) -> Request { .sign(blob: Data([1]), data: Data([2]), words: words, timeout: millis(60_000)) }

func serviceTests() {
    Harness.test("what_xpc_refused_is_never_heard_and_does_not_end_the_holder") {
        let rig = Rig()
        let (stranger, refused) = rig.connection()
        rig.service.refused(refused)
        expect(stranger.cancelled, "it is cancelled")
        expectEqual(rig.finished, 0, "a refused program alone does not end the holder")
        let (pledge, seat) = rig.agreed()
        let (other, second) = rig.connection()
        rig.service.refused(second)
        rig.service.ended(second)
        rig.send(.version(1), on: second)
        expect(other.silent, "something was sent to it")
        rig.send(.list, on: seat)
        expectEqual(pledge.reply(), .list([]), "pledge is served as before")
        expectEqual(rig.finished, 0)
        expect(!pledge.cancelled, "pledge's connection stays")
    }

    Harness.test("a_caller_of_another_user_is_refused_before_it_is_heard") {
        let rig = Rig()
        let (peer, seat) = rig.connection(user: user + 1)
        rig.send(.version(1), on: seat)
        expect(peer.cancelled, "it is cancelled")
        expect(peer.silent, "it was answered")
        expectEqual(rig.finished, 0, "it was never served")
    }

    Harness.test("the_holder_ends_with_the_last_connection_it_served_and_not_before") {
        let rig = Rig()
        let (_, first) = rig.agreed()
        let (_, second) = rig.agreed()
        let (_, silent) = rig.connection()
        rig.service.ended(silent)
        rig.service.ended(first)
        rig.service.ended(first)
        expectEqual(rig.finished, 0, "one is still served")
        rig.service.ended(second)
        expectEqual(rig.finished, 1)
    }

    Harness.test("a_message_that_is_not_one_frame_cancels_its_connection") {
        let list = HolderProtocol.frame(Request.list.message)
        for (what, frame) in [
            ("another form", nil), ("nothing", Data()), ("a length alone", Data([0, 0, 0, 0])),
            ("a frame cut short", list.dropLast()), ("a byte more", list + Data([0])), ("two frames", list + list),
            ("a message without its length", Request.list.message),
        ] as [(String, Data?)] {
            let rig = Rig()
            let (peer, seat) = rig.agreed()
            rig.service.delivered(frame, on: seat)
            expect(peer.cancelled, what)
            expect(peer.silent, "\(what): answered")
            expectEqual(rig.finished, 1, what)
        }
    }

    Harness.test("one_call_is_pending_in_the_process_and_another_connection_cannot_touch_it") {
        for request in [Request.list, .version(1), sign("w"), .stop] {
            let rig = Rig()
            let (pledge, seat) = rig.agreed()
            let (other, second) = rig.agreed()
            rig.send(sign("wait"), on: seat)
            expectSignal(rig.holder.asked, "the call is pending")
            rig.send(request, on: second)
            expect(other.cancelled, "\(request) on another connection")
            expect(other.silent, "\(request): answered")
            // A stop or an end is on the call as soon as the message is delivered.
            expect(
                rig.holder.pending?.closing == nil && pledge.silent && !pledge.cancelled,
                "\(request): the pending call was touched")
            rig.send(.stop, on: seat)
            expectEqual(pledge.reply(), .ending(.closed(.stop)), "its own stop")
            expectEqual(rig.finished, 0)
        }
    }

    Harness.test("when_the_connection_of_a_pending_call_ends_its_prompt_closes_and_nothing_is_written") {
        let ways: [(String, (Rig, Seat) -> Void)] = [
            ("it ends", { $0.service.ended($1) }),
            ("it sends another request", { $0.send(.list, on: $1) }),
            ("it sends what is no frame", { $0.service.delivered(nil, on: $1) }),
            ("what it sends is refused", { $0.service.refused($1) }),
        ]
        for (what, way) in ways {
            let rig = Rig()
            let (pledge, seat) = rig.agreed()
            rig.send(sign("wait"), on: seat)
            way(rig, seat)
            expectSignal(rig.holder.closed, "\(what): the prompt is closed")
            expect(pledge.silent, "\(what): something was written")
            expectEqual(rig.finished, 1, what)
        }
    }

    Harness.test("each_side_requires_the_other_signed_by_the_team_under_its_identifier") {
        let signed = "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
            + " and certificate leaf[subject.OU] = \"ABCDE12345\" and identifier \"de.example.pledge\""
        expectEqual(
            PeerRequirement.onPledge(team: "ABCDE12345", identifier: "de.example.pledge"),
            signed + " and !(entitlement[\"com.apple.security.get-task-allow\"] exists)"
                + " and !(entitlement[\"com.apple.security.cs.disable-library-validation\"] exists)"
                + " and !(entitlement[\"com.apple.security.cs.allow-dyld-environment-variables\"] exists)",
            "of pledge")
        expectEqual(PeerRequirement.onHolder(team: "ABCDE12345", identifier: "de.example.pledge"), signed, "of the holder")
        for identifier in ["", "a\" or anchor apple", "a b", "a\\", "pl\u{e9}dge"] {
            expect(!PeerRequirement.isIdentifier(identifier), "an identifier \(identifier)")
        }
        expect(PeerRequirement.isIdentifier("de.Example.pledge-try2"), "an identifier")
    }

    Harness.test("the_program_is_started_as_asking_or_automatic_and_nothing_else") {
        expectEqual(Role(arguments: ["h", "asking"])?.service("de.example.h"), "de.example.h.asking")
        expectEqual(Role(arguments: ["h", "automatic"])?.service("de.example.h"), "de.example.h.automatic")
        for line in [[], ["h"], ["h", ""], ["h", "Asking"], ["h", "asking", "x"], ["h", "de.example.h.asking"], ["asking"]] {
            expect(Role(arguments: line) == nil, "\(line)")
        }
    }
}
