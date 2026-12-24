import Testing
@testable import PolkadotUI

struct NetworksSummaryTests {
    @Test("All networks fine, with liveness not known yet, give no sign")
    func allFineGivesNoSign() {
        let summary = NetworksSummary(rows: [
            makeRow(.people),
            makeRow(.assetHub),
            makeRow(.bulletin),
            makeRow(.statementStore)
        ])

        #expect(summary.sign == .none)
    }

    @Test(
        "A row maps to its condition",
        arguments: [
            (makeRow(.people, liveness: 0.49), NetworkCondition.slow),
            (makeRow(.people, liveness: 0.5), .fine),
            (makeRow(.people, state: .connecting), .connecting),
            (makeRow(.people, state: .offline), .offline),
            // The provider still holds the previous indication after the connection dropped.
            (makeRow(.people, state: .offline, indication: .normal), .fine),
            (makeRow(.statementStore, indication: .outage(liveness: 0.1)), .fine)
        ]
    )
    func rowMapsToCondition(row: ChainConnectionStatusViewModel, expected: NetworkCondition) {
        #expect(NetworksSummary(rows: [row]).networks == [.init(icon: row.icon, condition: expected)])
    }

    @Test("One network in trouble gives its own sign")
    func singleTroubleGivesNetworkSign() {
        let summary = NetworksSummary(rows: [
            makeRow(.people),
            makeRow(.assetHub, liveness: 0.2),
            makeRow(.bulletin),
            makeRow(.statementStore)
        ])

        #expect(summary.sign == .network(.init(icon: .assetHub, condition: .slow)))
    }

    @Test("Two networks in the same condition share a sign")
    func sameConditionGivesSharedSign() {
        let summary = NetworksSummary(rows: [
            makeRow(.people, state: .connecting),
            makeRow(.assetHub),
            makeRow(.bulletin, state: .connecting),
            makeRow(.statementStore)
        ])

        #expect(summary.sign == .several(.connecting))
    }

    @Test(
        "The worst condition wins the sign, however many networks have a milder one",
        arguments: [
            (
                [
                    makeRow(.people, liveness: 0.2),
                    makeRow(.assetHub, liveness: 0.2),
                    makeRow(.bulletin, state: .connecting),
                    makeRow(.statementStore, state: .offline)
                ],
                NetworksSummary.Sign.network(.init(icon: .statementStore, condition: .offline))
            ),
            (
                [
                    makeRow(.people, state: .connecting),
                    makeRow(.assetHub, state: .connecting),
                    makeRow(.bulletin, liveness: 0.2),
                    makeRow(.statementStore)
                ],
                .network(.init(icon: .bulletin, condition: .slow))
            )
        ]
    )
    func worstConditionWinsSign(rows: [ChainConnectionStatusViewModel], expected: NetworksSummary.Sign) {
        #expect(NetworksSummary(rows: rows).sign == expected)
    }

    @Test("Networks are listed worst first, in the fixed order within a condition")
    func listsWorstFirst() {
        let summary = NetworksSummary(rows: [
            makeRow(.people),
            makeRow(.assetHub, liveness: 0.2),
            makeRow(.bulletin, liveness: 0.1),
            makeRow(.statementStore, state: .offline)
        ])

        #expect(summary.networksWorstFirst == [
            .init(icon: .statementStore, condition: .offline),
            .init(icon: .assetHub, condition: .slow),
            .init(icon: .bulletin, condition: .slow),
            .init(icon: .people, condition: .fine)
        ])
    }

    @Test("Networks keep the fixed order whatever the order of the rows")
    func shuffledRowsGiveFixedOrder() {
        let summary = NetworksSummary(rows: [
            makeRow(.statementStore),
            makeRow(.bulletin),
            makeRow(.people),
            makeRow(.assetHub)
        ])

        #expect(summary.networks.map(\.icon) == [.people, .assetHub, .bulletin, .statementStore])
    }
}

private func makeRow(
    _ icon: ChainStatusIcon,
    state: ChainConnectionState = .connected,
    liveness: Double? = nil,
    indication: ChainStatusIndication? = nil
) -> ChainConnectionStatusViewModel {
    ChainConnectionStatusViewModel(
        id: "\(icon)",
        title: "",
        state: state,
        stateTitle: "",
        icon: icon,
        indication: indication ?? .resolve(state: state, liveness: liveness),
        liveness: liveness,
        expectedBlockSeconds: 6
    )
}
