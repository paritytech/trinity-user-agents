import AsyncExtensions
import Foundation
import SubstrateStorageSubscription
@testable import Coinage

/// Hands each `subscribe` call to the test as a ``Subscription`` it can inspect and feed results into.
final class StubVoucherLocationChainReader: VoucherLocationChainReading, @unchecked Sendable {
    struct Subscription {
        let mappingKeys: Set<String>
        private let continuation: AsyncStream<MemberStatusResult>.Continuation

        init(mappingKeys: Set<String>, continuation: AsyncStream<MemberStatusResult>.Continuation) {
            self.mappingKeys = mappingKeys
            self.continuation = continuation
        }

        func send(_ result: MemberStatusResult) {
            continuation.yield(result)
        }
    }

    let keysPerPage: Int

    private let subscriptionsStream: AsyncStream<Subscription>
    private let subscriptionsContinuation: AsyncStream<Subscription>.Continuation
    private var subscriptionsIterator: AsyncStream<Subscription>.Iterator

    init(keysPerPage: Int = 255) {
        self.keysPerPage = keysPerPage
        (subscriptionsStream, subscriptionsContinuation) = AsyncStream.makeStream()
        subscriptionsIterator = subscriptionsStream.makeAsyncIterator()
    }

    func nextSubscription() async -> Subscription? {
        await subscriptionsIterator.next()
    }

    func ringKeysPageSize() async throws -> Int {
        keysPerPage
    }

    func subscribe(_ requests: [BatchStorageSubscriptionRequest]) -> AnyAsyncSequence<MemberStatusResult> {
        // Buffered, so a result the test sends before the pipeline starts iterating is not lost.
        let (stream, continuation) = AsyncStream<MemberStatusResult>.makeStream()
        subscriptionsContinuation.yield(Subscription(
            mappingKeys: Set(requests.compactMap(\.mappingKey)),
            continuation: continuation
        ))
        return stream.eraseToAnyAsyncSequence()
    }
}
