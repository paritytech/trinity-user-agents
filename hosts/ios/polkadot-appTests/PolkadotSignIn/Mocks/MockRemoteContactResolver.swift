@testable import polkadot_app
import Foundation
import SubstrateSdk

struct MockRemoteContactResolver: RemoteContactResolving {
    let result: Result<Chat.RemoteContact?, Error>
    let results: [AccountId: Result<Chat.RemoteContact?, Error>]

    init(result: Result<Chat.RemoteContact?, Error>) {
        self.result = result
        results = [:]
    }

    init(
        results: [AccountId: Result<Chat.RemoteContact?, Error>],
        default result: Result<Chat.RemoteContact?, Error> = .success(nil)
    ) {
        self.results = results
        self.result = result
    }

    func fetch(by accountId: AccountId) async throws -> Chat.RemoteContact? {
        try (results[accountId] ?? result).get()
    }
}
