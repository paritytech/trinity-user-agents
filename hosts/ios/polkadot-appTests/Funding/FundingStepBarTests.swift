import Testing
@testable import polkadot_app

/// Where the line of a session's timeline ends: at the dot the session
/// stands at while it runs, else at its last done milestone.
struct FundingStepBarTests {
    typealias Step = FundingStepBar.Step

    @Test(arguments: [(1, 1), (2, 2)])
    func aRunningSessionStandsAtADotPastItsLastMilestone(between: Int, position: Int) {
        let steps = [
            Step(title: "Started", state: .done),
            Step(title: "Received", state: .current(isAmber: false)),
            Step(title: "Added", state: .upcoming)
        ]

        #expect(FundingStepBar.position(steps: steps, between: between) == position)
    }

    @Test
    func theSecondStretchStartsAtTheSecondMilestone() {
        let steps = [
            Step(title: "Started", state: .done),
            Step(title: "Received", state: .done),
            Step(title: "Added", state: .current(isAmber: true))
        ]

        #expect(FundingStepBar.position(steps: steps, between: 2) == 5)
    }

    @Test
    func aFailedSessionStopsAtItsLastDoneMilestone() {
        let steps = [
            Step(title: "Started", state: .done),
            Step(title: "Received", state: .failed),
            Step(title: "Added", state: .upcoming)
        ]

        #expect(FundingStepBar.position(steps: steps, between: 2) == 0)
    }

    @Test
    func aFinishedSessionFillsTheLine() {
        let steps = ["Started", "Received", "Added"].map { Step(title: $0, state: .done) }

        #expect(FundingStepBar.position(steps: steps, between: 1) == 6)
    }
}
