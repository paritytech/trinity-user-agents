import Testing
import UIKit
@testable import IssueMonitoring
@testable import polkadot_app

struct AppLifecycleLoggerTests {
    private let notificationCenter = NotificationCenter()
    private let logger = RecordingLogger()

    @Test(arguments: [
        (UIApplication.didEnterBackgroundNotification, "didEnterBackground"),
        (UIApplication.willEnterForegroundNotification, "willEnterForeground"),
        (UIApplication.didBecomeActiveNotification, "didBecomeActive"),
        (UIApplication.willResignActiveNotification, "willResignActive"),
        (UIApplication.willTerminateNotification, "willTerminate"),
        (UIScene.willConnectNotification, "scene willConnect"),
        (UIScene.didDisconnectNotification, "scene didDisconnect"),
        (UIScene.didActivateNotification, "scene didActivate"),
        (UIScene.willDeactivateNotification, "scene willDeactivate"),
        (UIScene.willEnterForegroundNotification, "scene willEnterForeground"),
        (UIScene.didEnterBackgroundNotification, "scene didEnterBackground")
    ])
    func logsOneLinePerLifecycleChange(notification: Notification.Name, name: String) {
        // Given
        let lifecycleLogger = makeLifecycleLogger()
        lifecycleLogger.start()

        // When
        notificationCenter.post(name: notification, object: nil)

        // Then
        withExtendedLifetime(lifecycleLogger) {
            #expect(logger.lines == [.debug("App lifecycle: \(name)")])
        }
    }

    @Test func aMemoryWarningIsFollowedByTheMemoryReading() {
        // Given
        let lifecycleLogger = makeLifecycleLogger()
        lifecycleLogger.start()

        // When
        notificationCenter.post(name: UIApplication.didReceiveMemoryWarningNotification, object: nil)

        // Then
        withExtendedLifetime(lifecycleLogger) {
            #expect(logger.lines == [
                .debug("App lifecycle: didReceiveMemoryWarning"),
                .debug("Memory at memory warning: process=412MB headroom=1380MB")
            ])
        }
    }

    @Test func onlyTheTerminationLineIsFlushed() {
        // Given
        let lifecycleLogger = makeLifecycleLogger()
        lifecycleLogger.start()

        // When
        notificationCenter.post(name: UIApplication.didEnterBackgroundNotification, object: nil)
        notificationCenter.post(name: UIApplication.willTerminateNotification, object: nil)

        // Then
        withExtendedLifetime(lifecycleLogger) {
            #expect(logger.linesAtEachFlush == [
                [.debug("App lifecycle: didEnterBackground"), .debug("App lifecycle: willTerminate")]
            ])
        }
    }

    @Test func logsNothingOnceReleased() {
        // Given
        var lifecycleLogger: AppLifecycleLogger? = makeLifecycleLogger()
        lifecycleLogger?.start()

        // When
        lifecycleLogger = nil
        notificationCenter.post(name: UIApplication.didEnterBackgroundNotification, object: nil)

        // Then
        #expect(logger.lines.isEmpty)
    }

    private func makeLifecycleLogger() -> AppLifecycleLogger {
        AppLifecycleLogger(
            notificationCenter: notificationCenter,
            memoryReader: StubProcessMemoryReader(
                memory: ProcessMemory(footprintBytes: 412_000_000, headroomBytes: 1_380_000_000)
            ),
            logger: logger
        )
    }
}
