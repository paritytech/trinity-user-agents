import Foundation

/// Reports the update prompt that Remote Config's update builds call for on this build.
final class AppUpdatePromptInteractor {
    weak var presenter: AppUpdatePromptInteractorOutputProtocol?

    private let configObserver: RemoteConfigObserving
    private let installedBuild: UInt64

    private var observation: Task<Void, Never>?

    init(configObserver: RemoteConfigObserving, installedBuild: UInt64) {
        self.configObserver = configObserver
        self.installedBuild = installedBuild
    }

    deinit {
        observation?.cancel()
    }
}

extension AppUpdatePromptInteractor: AppUpdatePromptInteractorInputProtocol {
    func setup() {
        guard observation == nil else { return }

        observation = Task { [weak self, configObserver, installedBuild] in
            do {
                for try await config in configObserver.remoteConfigStream() {
                    let prompt = AppUpdatePrompt(installedBuild: installedBuild, builds: config.appUpdate)
                    await self?.presenter?.didReceive(prompt: prompt)
                }
            } catch {
                // The config stream only ends when the task is cancelled.
            }
        }
    }
}
