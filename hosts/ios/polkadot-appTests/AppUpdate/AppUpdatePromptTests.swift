import Foundation
import Testing

@testable import polkadot_app

@Suite("App update prompt")
struct AppUpdatePromptTests {
    private let testerPage = URL(string: "https://testflight.apple.com/join/example")!

    @Test("A build below the minimum must update")
    func belowMinimumIsRequired() {
        #expect(prompt(installed: 1_119, minimum: 1_120, latest: 1_121) == .required(updateUrl: testerPage))
    }

    @Test("A build at the minimum but below the latest is offered the update")
    func atMinimumIsRecommended() {
        #expect(
            prompt(installed: 1_120, minimum: 1_120, latest: 1_121)
                == .recommended(latestBuild: 1_121, updateUrl: testerPage)
        )
    }

    @Test("The latest build is not prompted")
    func latestIsNotPrompted() {
        #expect(prompt(installed: 1_121, minimum: 1_120, latest: 1_121) == AppUpdatePrompt.none)
    }

    // A local build carries a number no nightly has reached yet.
    @Test("A build above the latest is not prompted")
    func aboveLatestIsNotPrompted() {
        #expect(prompt(installed: 5_000, minimum: 1_120, latest: 1_121) == AppUpdatePrompt.none)
    }

    // Apps without their own condition get the template defaults, which must never prompt.
    @Test("Missing values never prompt")
    func missingValuesNeverPrompt() {
        #expect(prompt(installed: 28, minimum: 0, latest: 0) == AppUpdatePrompt.none)
    }

    @Test("Negative values count as no threshold")
    func negativeValuesAreNoThreshold() {
        #expect(prompt(installed: 1, minimum: -7, latest: -5) == AppUpdatePrompt.none)
    }

    @Test(
        "An update url that is not a web link is dropped",
        arguments: ["", "not a link", "ftp://example.com/app", "https://"]
    )
    func nonWebLinkIsDropped(url: String) {
        let builds = AppUpdateBuilds(minimumBuild: 1_120, latestBuild: 0, updateUrl: url)

        #expect(AppUpdatePrompt(installedBuild: 1_119, builds: builds) == .required(updateUrl: nil))
    }
}

private extension AppUpdatePromptTests {
    func prompt(installed: UInt64, minimum: Int64, latest: Int64) -> AppUpdatePrompt {
        AppUpdatePrompt(
            installedBuild: installed,
            builds: AppUpdateBuilds(minimumBuild: minimum, latestBuild: latest, updateUrl: testerPage.absoluteString)
        )
    }
}
