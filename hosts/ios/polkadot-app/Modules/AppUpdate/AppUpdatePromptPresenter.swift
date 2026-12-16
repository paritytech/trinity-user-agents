import Foundation

/// Decides which update prompt Remote Config's update builds call for. "Later" lasts until the app is next launched.
@MainActor
final class AppUpdatePromptPresenter {
    private let wireframe: AppUpdatePromptWireframeProtocol
    private let configObserver: RemoteConfigObserving
    private let installedBuild: UInt64

    private var builds = AppUpdateBuilds()
    private var dismissedLatestBuild: UInt64?
    private var shownPrompt = AppUpdatePrompt.none
    private var observation: Task<Void, Never>?

    init(
        wireframe: AppUpdatePromptWireframeProtocol,
        configObserver: RemoteConfigObserving,
        installedBuild: UInt64
    ) {
        self.wireframe = wireframe
        self.configObserver = configObserver
        self.installedBuild = installedBuild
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
            wireframe.hide()
            return
        }

        wireframe.show(prompt, onLater: { [weak self] in self?.dismiss(prompt) })
    }

    func dismiss(_ prompt: AppUpdatePrompt) {
        guard case let .recommended(latestBuild, _) = prompt else { return }
        dismissedLatestBuild = latestBuild
        render()
    }
}
