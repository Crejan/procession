import AppKit
import ServiceManagement
import SocketClient
import SwiftUI
import UserNotifications

// What both apps do with the system's user notifications and with their login item (the record
// `what-the-mac-apps-gain-for-the-next-candidate`, point 4 and point 6, question 1). Which states notify, and in which
// words, is the models' rule (`AlertBook`, `PledgeAlerts`, `PreserveAlerts`); this posts what the rule gives. Only the
// app posts: the daemons have no bundle. A notification of an app outside the App Store, signed with the hardened
// runtime and not sandboxed, needs no entitlement; the interruption level "time sensitive" would, and it is not used.

/// The notifications and the login item of one app. Every call is made on the main thread.
public final class AppAlerts: NSObject, ObservableObject, UNUserNotificationCenterDelegate {
    public enum Permission: Equatable {
        /// Not asked yet, or not answered yet.
        case unknown
        case allowed
        /// The person said no, or switched alerts off in System Settings: the app never asks again by itself.
        case refused
    }

    /// Asked once, with the app's first start; its own record, since the system asks only once whatever the app does.
    private static let loginItemOffered = "de.c-it-work.procession.loginItemOffered"

    @Published public private(set) var permission: Permission = .unknown
    @Published public private(set) var startsAtLogin = false
    /// The system holds the registration until the person allows it in Login Items.
    @Published public private(set) var needsApproval = false
    @Published public private(set) var loginFailed = false

    private var book = AlertBook()
    /// The states as the app last said them, so that a permission that comes later tells what is there.
    private var latest: [AppAlert]?
    private var activation: NSObjectProtocol?

    /// `swift run` and the like have no bundle, and with none the notification center cannot be used.
    private var bundled: Bool { Bundle.main.bundleURL.pathExtension == "app" }

    public override init() { super.init() }

    /// At the app's start: the system's question about alerts and sound, once; the login item, once; and both read
    /// again whenever the app comes to the front, since the person changes them in System Settings.
    public func start() {
        guard bundled else { return }
        UNUserNotificationCenter.current().delegate = self
        readPermission(askIfNew: true)
        if UserDefaults.standard.bool(forKey: AppAlerts.loginItemOffered) {
            readLogin()
        } else {
            UserDefaults.standard.set(true, forKey: AppAlerts.loginItemOffered)
            setStartsAtLogin(true)
        }
        activation = NotificationCenter.default.addObserver(
            forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main
        ) { [weak self] _ in
            self?.readPermission(askIfNew: false)
            self?.readLogin()
        }
    }

    /// The states there are now (nil where the app does not know them) and the changes that are no state. What is due is
    /// posted, at most one notification a call; a state that has ended is withdrawn.
    public func tell(states: [AppAlert]?, events: [AppAlert] = [], now: Date = Date()) {
        latest = states
        guard bundled, permission == .allowed, let states else { return }
        let plan = book.plan(states: states, events: events, now: now)
        let center = UNUserNotificationCenter.current()
        if !plan.withdraw.isEmpty {
            let identifiers = plan.withdraw.map { AppAlert.identifier(kind: $0) }
            center.removeDeliveredNotifications(withIdentifiers: identifiers)
        }
        for alert in plan.post {
            let content = UNMutableNotificationContent()
            content.title = alert.title
            content.body = alert.body
            content.sound = .default
            center.add(UNNotificationRequest(identifier: alert.identifier, content: content, trigger: nil))
        }
    }

    private func readPermission(askIfNew: Bool) {
        let center = UNUserNotificationCenter.current()
        center.getNotificationSettings { [weak self] settings in
            switch settings.authorizationStatus {
            case .notDetermined:
                guard askIfNew else { return }
                center.requestAuthorization(options: [.alert, .sound]) { granted, _ in
                    DispatchQueue.main.async { self?.take(granted ? .allowed : .refused) }
                }
            case .denied:
                DispatchQueue.main.async { self?.take(.refused) }
            default:
                let off = settings.alertSetting == .disabled
                DispatchQueue.main.async { self?.take(off ? .refused : .allowed) }
            }
        }
    }

    private func take(_ now: Permission) {
        guard now != permission else { return }
        permission = now
        if now == .allowed { tell(states: latest) }
    }

    public func setStartsAtLogin(_ on: Bool) {
        guard bundled else { return }
        do {
            if on {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
            loginFailed = false
        } catch {
            loginFailed = true
        }
        readLogin()
    }

    private func readLogin() {
        guard bundled else { return }
        let status = SMAppService.mainApp.status
        startsAtLogin = status == .enabled || status == .requiresApproval
        needsApproval = status == .requiresApproval
    }

    /// While the app is in front the system shows no notification unless the app asks it to.
    public func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .sound])
    }

    /// The notices the window shows above its panes: that notifications are off, and that the login item waits for the
    /// person. `what` names what the app would have told.
    public func notices(telling what: String) -> [Notice] {
        var notices: [Notice] = []
        if permission == .refused {
            notices.append(
                Notice(
                    "Notifications are off for this app, so it cannot tell you when \(what). This window shows the same.",
                    symbol: "bell.slash",
                    action: NoticeAction("Open notification settings") { AppAlerts.openNotificationSettings() }))
        }
        if needsApproval {
            notices.append(
                Notice(
                    "This app is set to start at login, and System Settings has to allow it.", symbol: "info.circle",
                    action: NoticeAction("Open Login Items") { SMAppService.openSystemSettingsLoginItems() }))
        }
        if loginFailed {
            notices.append(Notice("The system did not accept the change of starting at login.", symbol: "info.circle"))
        }
        return notices
    }

    static func openNotificationSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension") {
            NSWorkspace.shared.open(url)
        }
    }
}

/// The switch of the login item, for the menu of the menu bar item.
public struct StartAtLoginToggle: View {
    @ObservedObject private var alerts: AppAlerts

    public init(_ alerts: AppAlerts) { self.alerts = alerts }

    public var body: some View {
        Toggle(
            "Start at login",
            isOn: Binding(get: { alerts.startsAtLogin }, set: { alerts.setStartsAtLogin($0) }))
    }
}
