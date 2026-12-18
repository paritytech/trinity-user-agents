@testable import polkadot_app
import Foundation
import Operation_iOS

/// Answers availability checks from a script and records the names asked about. Only availability is served.
final class ScriptedUsernameOperationFactory: UsernameOperationFactoryProtocol, @unchecked Sendable {
    struct Unreachable: Error {}

    private let lock = NSLock()
    private let answers: [String: UsernameAvailableType]
    private let defaultAnswer: UsernameAvailableType
    private let unreachable: Set<String>
    private var checked: [String] = []

    init(
        answers: [String: UsernameAvailableType] = [:],
        defaultAnswer: UsernameAvailableType = .available(digits: [7]),
        unreachable: Set<String> = []
    ) {
        self.answers = answers
        self.defaultAnswer = defaultAnswer
        self.unreachable = unreachable
    }

    var checkedNames: [String] { lock.withLock { checked } }

    func availableUsernameWrapper(for username: String) -> CompoundOperationWrapper<UsernameAvailableType> {
        lock.withLock { checked.append(username) }
        guard !unreachable.contains(username) else { return .createWithError(Unreachable()) }
        return .createWithResult(answers[username] ?? defaultAnswer)
    }

    func searchUsernameWrapper(for _: UsernameRequestModel) -> CompoundOperationWrapper<[UsernameResponseModel]> {
        .createWithError(Unreachable())
    }

    func claimUsername(using _: RegisterUsernameParameters) -> CompoundOperationWrapper<UsernameResponse> {
        .createWithError(Unreachable())
    }

    func attester() -> CompoundOperationWrapper<UsernameAttester> {
        .createWithError(Unreachable())
    }
}
