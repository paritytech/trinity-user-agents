import Testing
@testable import PolkadotUI

@MainActor
struct MinimalOnboardingViewModelTests {
    typealias State = MinimalOnboardingViewModel.State

    /// A username takes Latin letters only; its number goes after the dot, so digits typed into the name are dropped.
    @Test(arguments: [
        ("LunarOtter", "lunarotter"),
        ("lunar otter 42!", "lunarotter"),
        ("ёжикfern", "fern"),
        ("abcdefghijklmnopqrstuvwxyz", "abcdefghijklmnopqrst")
    ])
    func typedNameKeepsLowerCaseLatinLettersUpToTwenty(typed: String, kept: String) {
        #expect(MinimalOnboardingViewModel.cleanName(typed) == kept)
    }

    @Test(arguments: [(5, 5), (0, 1), (42, 42), (120, 99)])
    func typedNumberStaysBetweenOneAndNinetyNine(typed: Int, kept: Int) {
        #expect(MinimalOnboardingViewModel.cleanDigits(typed) == kept)
    }

    /// Generated names were checked before they were offered, so their check shows nothing under the name.
    @Test func onlyTypedNamesShowTheirCheck() {
        let generated = State(name: "quietotter", digits: 7, isGenerated: true, status: .checking)
        let typed = State(name: "quietotter", digits: 7, isGenerated: false, status: .checking)

        #expect(MinimalOnboardingViewModel.hint(for: generated) == nil)
        #expect(MinimalOnboardingViewModel.hint(for: typed)?.text == String(localized: .minimalOnboardingNameChecking))
    }

    @Test func takenNameShowsWhetherGeneratedOrTyped() {
        let generated = State(name: "quietotter", digits: 7, isGenerated: true, status: .taken)

        #expect(MinimalOnboardingViewModel.hint(for: generated)?.text == String(localized: .claimUsernameIsTaken))
    }

    @Test func accountBeingMadeOrFailedOverridesTheNameHint() {
        var state = State(name: "quietotter", digits: 7, isGenerated: false, status: .available, creation: .running)
        #expect(MinimalOnboardingViewModel.hint(for: state)?.text == String(localized: .minimalOnboardingCreating))

        state.creation = .failed(message: "No connection")
        #expect(MinimalOnboardingViewModel.hint(for: state)?.text == "No connection")
    }

    @Test func shortNameNamesTheMinimum() {
        let state = State(name: "fern", digits: 7, isGenerated: false, status: .tooShort(minimum: 6))

        #expect(MinimalOnboardingViewModel.hint(for: state)?.text == "At least 6 characters")
    }
}
