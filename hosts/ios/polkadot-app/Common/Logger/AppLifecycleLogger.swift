import IssueMonitoring
import UIKit

final class AppLifecycleLogger {
    private static let events: [(notification: Notification.Name, name: String)] = [
        (UIApplication.didEnterBackgroundNotification, "didEnterBackground"),
        (UIApplication.willEnterForegroundNotification, "willEnterForeground"),
        (UIApplication.didBecomeActiveNotification, "didBecomeActive"),
        (UIApplication.willResignActiveNotification, "willResignActive"),
        (UIApplication.willTerminateNotification, "willTerminate"),
        (UIApplication.didReceiveMemoryWarningNotification, "didReceiveMemoryWarning"),
        (UIScene.willConnectNotification, "scene willConnect"),
        (UIScene.didDisconnectNotification, "scene didDisconnect"),
        (UIScene.didActivateNotification, "scene didActivate"),
        (UIScene.willDeactivateNotification, "scene willDeactivate"),
        (UIScene.willEnterForegroundNotification, "scene willEnterForeground"),
        (UIScene.didEnterBackgroundNotification, "scene didEnterBackground")
    ]

    private let notificationCenter: NotificationCenter
    private let memoryReader: ProcessMemoryReading
    private let logger: LoggerProtocol & LogFlushing
    private var observers: [NSObjectProtocol] = []

    init(
        notificationCenter: NotificationCenter = .default,
        memoryReader: ProcessMemoryReading = ProcessMemoryReader(),
        logger: LoggerProtocol & LogFlushing
    ) {
        self.notificationCenter = notificationCenter
        self.memoryReader = memoryReader
        self.logger = logger
    }

    deinit {
        observers.forEach(notificationCenter.removeObserver)
    }

    func start() {
        observers = Self.events.map { event in
            notificationCenter.addObserver(
                forName: event.notification,
                object: nil,
                queue: nil
            ) { [logger, memoryReader] _ in
                logger.debug("App lifecycle: \(event.name)")

                if event.notification == UIApplication.didReceiveMemoryWarningNotification {
                    logger.debug("Memory at memory warning: \(memoryReader.read().logLine)")
                }

                // The log file is written asynchronously and the process exits right after this notification.
                if event.notification == UIApplication.willTerminateNotification {
                    logger.flush()
                }
            }
        }
    }
}
