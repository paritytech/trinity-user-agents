import struct TrUAPIHost.ProductId
import Foundation
import os
import AsyncExtensions
import Products

/// The Pocket handlers running right now: one per product holding a card its
/// worker offers.
///
/// Separate from ``ProductPocketService`` because what starts and stops a
/// handler is decided by the collection and the product manifests alone, and by
/// nothing else the session holds.
final class PocketHandlers: PocketFaceStreamsResolving, @unchecked Sendable {
    private let runtimeProvider: any ProductWorkerRuntimeProviding
    private let published: any PublishedPocketCardsResolving
    private let logger: LoggerProtocol

    private let running = OSAllocatedUnfairLock(initialState: Running())
    /// Sent on every change so a card already on screen can wait for the
    /// handler that will draw it, rather than being told there is none.
    private let announced = AsyncCurrentValueSubject<[ProductId: TrUAPIPocketHandler]>([:])

    private struct Running {
        var handlers: [ProductId: TrUAPIPocketHandler] = [:]
        var settling: Task<Void, Never>?
        var stopped = false
    }

    init(
        runtimeProvider: any ProductWorkerRuntimeProviding,
        published: any PublishedPocketCardsResolving,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.runtimeProvider = runtimeProvider
        self.published = published
        self.logger = logger
    }

    func handler(of productId: ProductId) -> TrUAPIPocketHandler? {
        running.withLock { $0.handlers[productId] }
    }

    func streams(of productId: ProductId) -> (any PocketFaceStreaming)? {
        handler(of: productId)
    }

    func awaitStreams(of productId: ProductId) async -> (any PocketFaceStreaming)? {
        for await handler in announced.map({ $0[productId] }) {
            if let handler { return handler }
        }

        return nil
    }

    /// Reconciles beside the collection rather than in front of the next
    /// change, and keeps asking while a lookup is unanswered: a chain read that
    /// did not land must not leave a card static until the collection next
    /// moves, which may be never.
    func settle(_ cards: [PocketCardEntry]) {
        running.withLock { running in
            guard !running.stopped else { return }

            running.settling?.cancel()
            running.settling = Task { [weak self] in
                var attempt = 0
                while !Task.isCancelled {
                    guard let self, await !reconcile(cards) else { return }

                    try? await Task.sleep(for: reopenDelay(after: attempt))
                    attempt += 1
                }
            }
        }
    }

    /// Gives back every worker request these handlers took. Nothing else holds
    /// a way back to them.
    func stop() {
        let held = running.withLock { running -> [TrUAPIPocketHandler] in
            running.stopped = true
            running.settling?.cancel()
            running.settling = nil

            let held = Array(running.handlers.values)
            running.handlers = [:]
            return held
        }

        announced.send([:])
        announced.send(.finished)

        for handler in held {
            handler.dispose()
        }
    }

    /// Starts a handler for every product holding a card its worker offers, and
    /// stops the ones left without. The offer check is what keeps the
    /// host-placed card every Pocket carries from booting a worker for a
    /// product that draws nothing.
    ///
    /// Answers whether every card was looked up conclusively.
    func reconcile(_ cards: [PocketCardEntry]) async -> Bool {
        var offered: Set<ProductId> = []
        var unread: Set<ProductId> = []

        for card in cards where !offered.contains(card.key.productId) {
            switch await offer(of: card.key) {
            case .offered: offered.insert(card.key.productId)
            case .notOffered: break
            case .unanswered: unread.insert(card.key.productId)
            }
        }

        let missing = running.withLock { [offered] running in
            running.stopped ? [] : offered.subtracting(running.handlers.keys)
        }
        // Claim outside the lock. The engine can call back before a claim returns.
        let additions = missing.compactMap { productId -> TrUAPIPocketHandler? in
            guard !Task.isCancelled else { return nil }

            do {
                let runtime = try runtimeProvider.sharedRuntime()
                return try TrUAPIPocketHandler(productId: productId, runtime: runtime, logger: logger)
            } catch {
                logger.error("[pocket] \(productId)'s cards have no worker to draw them: \(error)")
                return nil
            }
        }

        // A failed lookup must leave an existing worker drawing until the retry.
        let keep = offered.union(unread)
        let stopped = running.withLock { running -> [TrUAPIPocketHandler] in
            guard !running.stopped, !Task.isCancelled else { return additions }

            let stopped = running.handlers.filter { !keep.contains($0.key) }
            for productId in stopped.keys {
                running.handlers[productId] = nil
            }
            for handler in additions {
                running.handlers[handler.productId] = handler
            }

            announced.send(running.handlers)
            return Array(stopped.values)
        }

        for handler in stopped {
            handler.dispose()
        }

        return unread.isEmpty
    }
}

private extension PocketHandlers {
    enum Offer {
        case offered
        case notOffered
        /// A read that did not land, which is not the product saying no.
        case unanswered
    }

    func offer(of key: PocketCardKey) async -> Offer {
        do {
            _ = try await published.find(productId: key.productId, cardId: key.cardId)
            return .offered
        } catch let refusal as PocketPublishError {
            logger.debug("[pocket] \(key.cardId.value): \(refusal); it keeps the face it has")
            return .notOffered
        } catch {
            logger.warning("[pocket] \(key.cardId.value) could not be looked up, asking again: \(error)")
            return .unanswered
        }
    }
}
