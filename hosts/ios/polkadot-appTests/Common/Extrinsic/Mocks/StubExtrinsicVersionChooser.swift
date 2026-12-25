import Foundation
import TrUAPIHost
@testable import polkadot_app

/// Stands in for the core's `HostTransaction.extrinsicVersion(metadata:)`.
final class StubExtrinsicVersionChooser: ExtrinsicVersionChoosing, @unchecked Sendable {
    struct Question: Equatable {
        let metadata: Data
        let transaction: HostTransaction
    }

    struct UnknownMetadata: Error {}

    private let answers: [Data: ExtrinsicVersion]
    private(set) var asked: [Question] = []

    init(answers: [Data: ExtrinsicVersion]) {
        self.answers = answers
    }

    func extrinsicVersion(for transaction: HostTransaction, metadata: Data) throws -> ExtrinsicVersion {
        asked.append(Question(metadata: metadata, transaction: transaction))
        guard let answer = answers[metadata] else { throw UnknownMetadata() }
        return answer
    }
}
