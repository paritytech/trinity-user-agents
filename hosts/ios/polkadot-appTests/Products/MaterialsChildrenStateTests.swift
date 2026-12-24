import Materials
import Testing
@testable import polkadot_app

@Suite("Materials children state")
struct MaterialsChildrenStateTests {
    @Test(
        "A node must not take a Base before its images first load, and must keep its last Base while one reloads",
        arguments: [
            (false, false, MaterialsChildrenState.loading),
            (false, true, MaterialsChildrenState.loading),
            (true, true, MaterialsChildrenState.reloading),
            (true, false, MaterialsChildrenState.settled(revision: 7)),
        ]
    )
    func mapsWidgetChildrenToNodeState(isSettled: Bool, isLoading: Bool, expected: MaterialsChildrenState) {
        let state = MaterialsChildrenState(revision: 7, isSettled: isSettled, isLoading: isLoading)
        #expect(state == expected)
    }
}
