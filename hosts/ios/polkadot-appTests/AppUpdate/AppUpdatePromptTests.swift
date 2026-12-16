import Foundation
import Testing

@testable import polkadot_app

@Suite("App update prompt")
struct AppUpdatePromptTests {
    private let testerPage = URL(string: "https://testflight.apple.com/join/example")!

    @Test("A build below the minimum must update")
    func belowMinimumIsRequired() {
        #expect(prompt(installed: 1_119, minimum: "1120", latest: "1121") == .required(updateUrl: testerPage))
    }

    @Test("A build at the minimum but below the latest is offered the update")
    func atMinimumIsRecommended() {
        #expect(
            prompt(installed: 1_120, minimum: "1120", latest: "1121")
                == .recommended(latestBuild: 1_121, updateUrl: testerPage)
        )
    }

    @Test("The latest build is not prompted")
    func latestIsNotPrompted() {
        #expect(prompt(installed: 1_121, minimum: "1120", latest: "1121") == AppUpdatePrompt.none)
    }

    // A local build carries a number no nightly has reached yet.
    @Test("A build above the latest is not prompted")
    func aboveLatestIsNotPrompted() {
        #expect(prompt(installed: 5_000, minimum: "1120", latest: "1121") == AppUpdatePrompt.none)
    }

    // Apps without their own condition get the template defaults, which must never prompt.
    @Test("Missing values never prompt")
    func missingValuesNeverPrompt() {
        #expect(prompt(installed: 28, minimum: "", latest: "") == AppUpdatePrompt.none)
    }

    @Test("Values that are not whole numbers count as no threshold")
    func malformedValuesAreNoThreshold() {
        #expect(prompt(installed: 1, minimum: "7.0", latest: "-5") == AppUpdatePrompt.none)
    }

    @Test("A malformed latest does not hide a required update")
    func malformedLatestKeepsRequired() {
        #expect(prompt(installed: 1_119, minimum: " 1120 ", latest: "soon") == .required(updateUrl: testerPage))
    }

    @Test(
        "An update url that is not a web link is dropped",
        arguments: ["", "not a link", "ftp://example.com/app", "https://"]
    )
    func nonWebLinkIsDropped(url: String) {
        let builds = AppUpdateBuilds(minimumBuild: "1120", latestBuild: "", updateUrl: url)

        #expect(AppUpdatePrompt(installedBuild: 1_119, builds: builds, dismissedLatestBuild: nil) ==
            .required(updateUrl: nil))
    }

    @Test("A dismissed update stays hidden until a newer build is offered")
    func dismissedUntilNewerBuild() {
        let afterDismiss = prompt(installed: 1_110, minimum: "1110", latest: "1120", dismissed: 1_120)
        let afterNewerNightly = prompt(installed: 1_110, minimum: "1110", latest: "1121", dismissed: 1_120)

        #expect(
            [afterDismiss, afterNewerNightly]
                == [AppUpdatePrompt.none, .recommended(latestBuild: 1_121, updateUrl: testerPage)]
        )
    }

    @Test("Dismissing does not hide a required update")
    func dismissDoesNotHideRequired() {
        #expect(
            prompt(installed: 1_119, minimum: "1120", latest: "1121", dismissed: 1_121)
                == .required(updateUrl: testerPage)
        )
    }
}

private extension AppUpdatePromptTests {
    func prompt(installed: UInt64, minimum: String, latest: String, dismissed: UInt64? = nil) -> AppUpdatePrompt {
        AppUpdatePrompt(
            installedBuild: installed,
            builds: AppUpdateBuilds(minimumBuild: minimum, latestBuild: latest, updateUrl: testerPage.absoluteString),
            dismissedLatestBuild: dismissed
        )
    }
}
