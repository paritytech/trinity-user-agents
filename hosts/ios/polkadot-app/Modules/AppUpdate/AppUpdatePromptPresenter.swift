import SwiftUI
import UIKit

/// Shows the update prompt that Remote Config's update builds call for, in a window above the app's own, so
/// nothing the app presents later can cover a required update. "Later" lasts until the app is next launched.
@MainActor
final class AppUpdatePromptPresenter {
    private let configObserver: RemoteConfigObserving
    private let installedBuild: UInt64
    private let windowScene: UIWindowScene
    private let application: UIApplication

    private var builds = AppUpdateBuilds()
    private var dismissedLatestBuild: UInt64?
    private var shownPrompt = AppUpdatePrompt.none
    private var window: UIWindow?
    private var appKeyWindow: UIWindow?
    private var observation: Task<Void, Never>?

    init(
        configObserver: RemoteConfigObserving,
        installedBuild: UInt64,
        windowScene: UIWindowScene,
        application: UIApplication
    ) {
        self.configObserver = configObserver
        self.installedBuild = installedBuild
        self.windowScene = windowScene
        self.application = application
    }

    deinit {
        observation?.cancel()
    }

    func setup() {
        guard observation == nil else { return }

        observation = Task { [configObserver, weak self] in
            do {
                for try await config in configObserver.remoteConfigStream() {
                    self?.builds = config.appUpdate
                    self?.render()
                }
            } catch {
                // The config stream only ends when the task is cancelled.
            }
        }
    }
}

private extension AppUpdatePromptPresenter {
    func render() {
        let prompt = AppUpdatePrompt(
            installedBuild: installedBuild,
            builds: builds,
            dismissedLatestBuild: dismissedLatestBuild
        )
        guard prompt != shownPrompt else { return }
        shownPrompt = prompt

        guard prompt != .none else {
            window?.isHidden = true
            window = nil
            appKeyWindow?.makeKey()
            appKeyWindow = nil
            return
        }

        let window = window ?? makeWindow()
        self.window = window
        window.rootViewController = UIHostingController(rootView: AppUpdatePromptView(
            prompt: prompt,
            onUpdate: { [application] url in application.open(url) },
            onLater: { [weak self] in self?.dismiss(prompt) }
        ))
        window.rootViewController?.view.backgroundColor = .clear
        takeKeyboardFocus(for: window)
    }

    // A keyboard raised by the app underneath would otherwise stay above the prompt and could cover its buttons.
    func takeKeyboardFocus(for window: UIWindow) {
        guard !window.isKeyWindow else { return }

        appKeyWindow = windowScene.keyWindow
        windowScene.windows.forEach { $0.endEditing(true) }
        window.makeKeyAndVisible()
    }

    func dismiss(_ prompt: AppUpdatePrompt) {
        guard case let .recommended(latestBuild, _) = prompt else { return }
        dismissedLatestBuild = latestBuild
        render()
    }

    func makeWindow() -> UIWindow {
        let window = UIWindow(windowScene: windowScene)
        window.windowLevel = .alert
        window.backgroundColor = .clear
        return window
    }
}
