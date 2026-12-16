import Foundation

enum AppUpdatePrompt: Equatable {
    case none
    case recommended(latestBuild: UInt64, updateUrl: URL?)
    case required(updateUrl: URL?)

    init(installedBuild: UInt64, builds: AppUpdateBuilds, dismissedLatestBuild: UInt64?) {
        if installedBuild < builds.minimumBuild {
            self = .required(updateUrl: builds.updateUrl)
        } else if installedBuild < builds.latestBuild, builds.latestBuild != dismissedLatestBuild {
            self = .recommended(latestBuild: builds.latestBuild, updateUrl: builds.updateUrl)
        } else {
            self = .none
        }
    }
}
