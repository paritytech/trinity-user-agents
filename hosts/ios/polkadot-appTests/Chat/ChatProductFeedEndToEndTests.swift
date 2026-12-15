import AsyncExtensions
import ChainRegistry
import Foundation
import Keystore_iOS
import Testing
import TrUAPIHost
import WebKit
@testable import polkadot_app

/// A product's `chat.updateFeed` through the whole iOS host: the product SDK in a web view, the core's wire bridge
/// and dispatch, the rust chat bridge, and the chat store that decides each update with the core's rules in its
/// write transaction. The recorder lists the answer of every `updateFeed` the core made and changes none.
@MainActor
@Suite(.serialized, .timeLimit(.minutes(2)))
struct ChatProductFeedEndToEndTests {
    @Test func aNewMessageIsStoredUnderTheRoomScopedIdAndCountsAsUnread() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }

        #expect(try await product.post("m1", text: "hi") == "Applied")

        #expect(product.recorder.outcomes == [.applied])
        #expect(try await product.messages().map(\.messageId) == [product.stored("m1")])
        #expect(try await product.messages().map(\.content) == [.text("hi")])
        #expect(try await product.unreadCount() == 1)
    }

    @Test func aSecondNewMessageWithTheSameIdIsADuplicate() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        _ = try await product.post("m1", text: "first")

        #expect(try await product.post("m1", text: "second") == "DuplicateMessage")

        #expect(product.recorder.outcomes == [.applied, .refused(error: .duplicateMessage)])
        #expect(try await product.messages().map(\.content) == [.text("first")])
        #expect(try await product.unreadCount() == 1)
    }

    /// The bridge holds each update until both have reached it, so both enter the store together. The store
    /// decides each in its write transaction, so one is stored and the other finds it. A screen that follows the
    /// chat then shows the one stored message.
    @Test func twoConcurrentNewMessagesWithOneIdStoreOne() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        var chats = product.followChat()
        _ = try await chats.next()
        product.recorder.holdTheNextUpdates(until: 2)

        let answers = try await product.postTwice("m1")

        #expect(answers.sorted() == ["Applied", "DuplicateMessage"])
        #expect(product.recorder.outcomes.count == 2)
        #expect(Set(product.recorder.outcomes) == [.applied, .refused(error: .duplicateMessage)])
        #expect(try await product.messages().map(\.messageId) == [product.stored("m1")])
        #expect(try await product.unreadCount() == 1)
        var shownMessageId: String?
        var emissions = 0
        while shownMessageId == nil, emissions < 10 {
            guard let chat = try await chats.next() else {
                Issue.record("the chat stream ended before it showed the message")
                break
            }
            shownMessageId = chat?.message?.messageId
            emissions += 1
        }
        #expect(shownMessageId == product.stored("m1"))
    }

    /// The store decides from what it holds, so an edit of a message of the user is refused and writes nothing.
    @Test func anEditOfAMessageOfTheUserIsRefusedWithoutAWrite() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        try await product.fixture.save(product.fixture.userMessage(.text("mine"), roomId: product.roomId, id: "u1"))

        #expect(try await product.edit("u1", text: "theirs") == "NotOwner")

        #expect(product.recorder.outcomes == [.refused(error: .notOwner)])
        #expect(try await product.messages().map(\.content) == [.text("mine")])
    }

    @Test func aChangeToAMessageTheRoomDoesNotHoldIsRefused() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }

        #expect(try await product.delete("nope") == "UnknownMessage")

        #expect(product.recorder.outcomes == [.refused(error: .unknownMessage)])
        #expect(try await product.messages().isEmpty)
    }

    /// The core never sends an update again: a write whose answer is lost stays the one write.
    @Test func aWriteWhoseAnswerIsLostIsNotWrittenAgain() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        product.recorder.loseTheAnswerOfTheNextUpdate()

        #expect(try await product.post("m1", text: "once") == "HostFailure")

        #expect(product.recorder.outcomes == [.applied])
        #expect(try await product.messages().map(\.content) == [.text("once")])
    }
}

// MARK: - The product

/// One product on a real runtime: its execution serves the rust chat bridge on a chat store in memory, and a web
/// view runs the product SDK against the execution's wire bridge.
@MainActor
private final class FeedProduct {
    static let productId = "game.testnet"

    let fixture: ProductRoomFixture
    let recorder: RecordingFeedBridge
    let roomId: String
    private let runtime: TrUAPIHostRuntime
    private let execution: TrUAPIProductExecution
    private let webView: WKWebView

    private init(
        fixture: ProductRoomFixture,
        recorder: RecordingFeedBridge,
        roomId: String,
        runtime: TrUAPIHostRuntime,
        execution: TrUAPIProductExecution,
        webView: WKWebView
    ) {
        self.fixture = fixture
        self.recorder = recorder
        self.roomId = roomId
        self.runtime = runtime
        self.execution = execution
        self.webView = webView
    }

    static func open() async throws -> FeedProduct {
        let fixture = ProductRoomFixture(concurrencyMode: CoreDataConcurrencyPolicy.app)
        let bridge = await fixture.bridge()
        let recorder = RecordingFeedBridge(wrapping: bridge)
        // The configuration the app starts with, which activates a local session: Chat answers only a signed-in
        // user.
        let runtime = try TrUAPIHostRuntime(
            bridge: makeRuntimeBridge(),
            runtimeConfig: TrUAPIHostRuntimeProvider.makeRuntimeConfig(
                secret: Data(repeating: 7, count: 32),
                liteUsername: nil,
                databaseDirectory: makeDatabaseDirectory(),
                deviceEncryptionKey: nil,
                materialsEnabled: false
            )
        )
        let execution = try runtime.openProductExecution(
            bridge: bridge,
            configuration: ProductExecutionConfig(productId: ProductId(productId), executionKind: .worker),
            chat: recorder
        )

        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        let webView = WKWebView(frame: .zero, configuration: configuration)
        do {
            try TrUAPIHost.installProductScripts(into: webView, endpoint: execution.startWsBridge())
            let sdk = try productSdk()
            webView.configuration.userContentController.addUserScript(WKUserScript(
                source: sdk,
                injectionTime: .atDocumentStart,
                forMainFrameOnly: true
            ))
            try await PageLoad.load("<html><body></body></html>", into: webView)
            let roomId = try await webView.callAsyncJavaScript(
                """
                const created = await truapiTestSdk.getClientSync().chat.createRoom({
                    roomIdSource: "lobby",
                    name: "Lobby",
                    config: { productSource: false, reactionDetails: false },
                });
                if (created.isErr()) throw new Error("createRoom failed: " + created.error.tag);
                return created.value.roomId;
                """,
                contentWorld: .page
            ) as? String
            return try FeedProduct(
                fixture: fixture,
                recorder: recorder,
                roomId: #require(roomId),
                runtime: runtime,
                execution: execution,
                webView: webView
            )
        } catch {
            execution.close()
            throw error
        }
    }

    func close() {
        webView.stopLoading()
        execution.close()
        withExtendedLifetime(runtime) {}
    }

    /// Sends a `New` text message, and answers `Applied` or the error the product received.
    func post(_ messageId: String, text: String) async throws -> String {
        try await updateFeed(
            """
            { tag: "New", value: {
                messageId, origin: { participantId: "product" }, timestamp: 1700000000000n,
                body: { tag: "Text", value: { text } }, status: "Sent", reactions: [], request: false,
            } }
            """,
            arguments: ["messageId": messageId, "text": text]
        )
    }

    func edit(_ messageId: String, text: String) async throws -> String {
        try await updateFeed(
            #"{ tag: "Edited", value: { messageId, body: { tag: "Text", value: { text } }, editedAt: 1700000000500n } }"#,
            arguments: ["messageId": messageId, "text": text]
        )
    }

    func delete(_ messageId: String) async throws -> String {
        try await updateFeed(#"{ tag: "Deleted", value: { messageId } }"#, arguments: ["messageId": messageId])
    }

    /// Sends two `New` messages with one id without waiting for the first answer.
    func postTwice(_ messageId: String) async throws -> [String] {
        let answers = try await webView.callAsyncJavaScript(
            Self.answerFunction + """
            const message = (text) => ({ tag: "New", value: {
                messageId, origin: { participantId: "product" }, timestamp: 1700000000000n,
                body: { tag: "Text", value: { text } }, status: "Sent", reactions: [], request: false,
            } });
            const chat = truapiTestSdk.getClientSync().chat;
            return Promise.all(["a", "b"].map((text) => chat.updateFeed({ roomId, update: message(text) }).then(answer)));
            """,
            arguments: ["roomId": roomId, "messageId": messageId],
            contentWorld: .page
        )
        return try #require(answers as? [String])
    }

    /// The id under which the store keeps a pushed message, in the format the core pins: `<chat key>/<message id>`.
    func stored(_ messageId: String) -> String {
        "\(fixture.chatId(roomId).rawRepresentation)/\(messageId)"
    }

    func messages() async throws -> [Chat.LocalMessage] {
        try await fixture.messages(roomId)
    }

    func unreadCount() async throws -> Int? {
        try await fixture.storedChat(roomId)?.unreadDisplayMessageCount
    }

    /// The chat as an open screen follows it: each value is what the store committed.
    func followChat() -> AnyAsyncSequence<Chat.LocalModel?>.AsyncIterator {
        ChatContactDataProviderFactory(repositoryFactory: ChatContactRepositoryFactory(storageFacade: fixture.storageFacade))
            .subscribeChat(by: fixture.chatId(roomId))
            .makeAsyncIterator()
    }

    private func updateFeed(_ update: String, arguments: [String: Any]) async throws -> String {
        let answer = try await webView.callAsyncJavaScript(
            Self.answerFunction + """
            const update = \(update);
            return answer(await truapiTestSdk.getClientSync().chat.updateFeed({ roomId, update }));
            """,
            arguments: arguments.merging(["roomId": roomId]) { first, _ in first },
            contentWorld: .page
        )
        return try #require(answer as? String)
    }

    /// `Applied`, the domain error, or the tag of any other error.
    private static let answerFunction = """
    const answer = (result) => {
        if (result.isOk()) return "Applied";
        const error = result.error;
        return error.tag === "Domain" ? String(error.value.value) : error.tag;
    };
    """
}

// MARK: - The recorder

/// The rust chat bridge as the core reaches it, with the answer of every `updateFeed` the core made, in order. It
/// decides nothing and changes no answer. A test can hold the next updates until they have all arrived, and lose
/// the answer of the next update after the store applied it.
private final class RecordingFeedBridge: ChatHostBridge, @unchecked Sendable {
    let wrapped: RustChatExecutionBridge
    private let lock = NSLock()
    private var recorded: [ChatFeedOutcome] = []
    private var loseNextAnswer = false
    private var rendezvous: Rendezvous?

    init(wrapping wrapped: RustChatExecutionBridge) {
        self.wrapped = wrapped
    }

    var outcomes: [ChatFeedOutcome] {
        lock.withLock { recorded }
    }

    /// The store still applies the next update, but the core gets an error in place of its answer.
    func loseTheAnswerOfTheNextUpdate() {
        lock.withLock { loseNextAnswer = true }
    }

    /// Each of the next `parties` updates waits here until all of them have arrived, so they reach the store
    /// together. An update still waiting ten seconds after this call fails.
    func holdTheNextUpdates(until parties: Int) {
        let meeting = Rendezvous(parties: parties, deadline: .seconds(10))
        lock.withLock { rendezvous = meeting }
    }

    func updateFeed(roomId: String, update: ChatFeedUpdate, persist: Bool) async throws -> ChatFeedOutcome {
        if let rendezvous = lock.withLock({ rendezvous }) {
            do {
                try await rendezvous.arrive()
            } catch {
                throw HostRejection.Rejected(reason: "the other updates did not reach the bridge")
            }
        }
        let outcome = try await wrapped.updateFeed(roomId: roomId, update: update, persist: persist)
        let lost = lock.withLock {
            recorded.append(outcome)
            defer { loseNextAnswer = false }
            return loseNextAnswer
        }
        if lost {
            throw HostRejection.Rejected(reason: "the answer of the update was lost")
        }
        return outcome
    }

    func createRoom(roomId: String, name: String, icon: String) async throws -> ChatRoomRegistrationStatus {
        try await wrapped.createRoom(roomId: roomId, name: name, icon: icon)
    }

    func createRoom(
        roomId: String,
        name: String,
        icon: ImageSource?,
        config: ChatRoomConfig
    ) async throws -> ChatRoomRegistrationStatus {
        try await wrapped.createRoom(roomId: roomId, name: name, icon: icon, config: config)
    }

    func registerBot(botId: String, name: String, icon: String) async throws -> ChatBotRegistrationStatus {
        try await wrapped.registerBot(botId: botId, name: name, icon: icon)
    }

    func postMessage(roomId: String, content: ChatMessageContent, alt: String?) async throws -> String {
        try await wrapped.postMessage(roomId: roomId, content: content, alt: alt)
    }

    func setRoomFooter(roomId: String, footer: ChatRoomFooter) async throws {
        try await wrapped.setRoomFooter(roomId: roomId, footer: footer)
    }

    func listRooms() async throws -> [ChatRoom] {
        try await wrapped.listRooms()
    }

    func room(roomId: String) async throws -> ChatRoomState {
        try await wrapped.room(roomId: roomId)
    }

    func setRoomMetadata(roomId: String, metadata: ChatRoomMetadata) async throws -> ChatRoomChangeOutcome {
        try await wrapped.setRoomMetadata(roomId: roomId, metadata: metadata)
    }

    func setRoomPreview(roomId: String, preview: ChatRoomPreview) async throws -> ChatRoomChangeOutcome {
        try await wrapped.setRoomPreview(roomId: roomId, preview: preview)
    }

    func deleteRoom(roomId: String) async throws -> ChatRoomChangeOutcome {
        try await wrapped.deleteRoom(roomId: roomId)
    }
}

/// A meeting point for a fixed number of parties. Each waits without blocking a thread until the last one arrives;
/// a party that arrives after them passes. The parties still waiting at the deadline fail. The deadline only bounds
/// a test that would otherwise hang; it orders nothing.
private final class Rendezvous: @unchecked Sendable {
    struct Deadline: Error {}

    private let lock = NSLock()
    private let parties: Int
    private var arrived = 0
    private var waiting: [CheckedContinuation<Void, Error>] = []

    init(parties: Int, deadline: Duration) {
        self.parties = parties
        Task { [weak self] in
            try? await Task.sleep(for: deadline)
            self?.failWaiting()
        }
    }

    func arrive() async throws {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
            let released: [CheckedContinuation<Void, Error>] = lock.withLock {
                arrived += 1
                if arrived < parties {
                    waiting.append(continuation)
                    return []
                }
                defer { waiting = [] }
                return waiting + [continuation]
            }
            released.forEach { $0.resume() }
        }
    }

    private func failWaiting() {
        let stale = lock.withLock {
            defer { waiting = [] }
            return waiting
        }
        stale.forEach { $0.resume(throwing: Deadline()) }
    }
}

// MARK: - Setup

/// The SDK a product ships, as `npm run build:test-sdk` in `js/container` bundles it. CI builds it with the core.
private func productSdk() throws -> String {
    let root = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent() // Chat
        .deletingLastPathComponent() // polkadot-appTests
        .deletingLastPathComponent() // ios
        .deletingLastPathComponent() // hosts
        .deletingLastPathComponent()
    let sdk = root.appendingPathComponent("js/container/dist/truapi-test-sdk.js")
    do {
        return try String(contentsOf: sdk, encoding: .utf8)
    } catch {
        Issue.record("Build the product SDK first: npm run build:test-sdk --prefix js/container (\(sdk.path))")
        throw error
    }
}

private func makeRuntimeBridge() -> RustHostRuntimeBridge {
    let chainRegistry = MockChainRegistry()
    return RustHostRuntimeBridge(
        chainRegistry: chainRegistry,
        coreStorage: TrUAPILocalStorage.createCoreLocalStorage(
            defaults: UserDefaults(suiteName: "io.polkadotapp.tests.chat-feed-end-to-end") ?? .standard
        ),
        chainConnections: TrUAPIV2SpecConnectionPool(
            chainRegistry: chainRegistry,
            applicationHandler: MockApplicationHandler(),
            dateProvider: MockDateProvider()
        ),
        confirmationPresenter: MockConfirmationPresenter(),
        backedUpInstallation: TrUAPIBackedUpInstallation(),
        encryptedStorage: TrUAPIEncryptedStorage(keychain: InMemoryKeychain()),
        logger: Logger.shared
    )
}

private func makeDatabaseDirectory() throws -> String {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
    return directory.path
}

private final class PageLoad: NSObject, WKNavigationDelegate {
    private var continuation: CheckedContinuation<Void, Error>?

    @MainActor
    static func load(_ html: String, into webView: WKWebView) async throws {
        let load = PageLoad()
        webView.navigationDelegate = load
        defer { webView.navigationDelegate = nil }
        try await withCheckedThrowingContinuation { continuation in
            load.continuation = continuation
            webView.loadHTMLString(html, baseURL: URL(string: "http://localhost/"))
        }
    }

    func webView(_: WKWebView, didFinish _: WKNavigation!) {
        continuation?.resume()
        continuation = nil
    }

    func webView(_: WKWebView, didFail _: WKNavigation!, withError error: Error) {
        continuation?.resume(throwing: error)
        continuation = nil
    }

    func webView(_: WKWebView, didFailProvisionalNavigation _: WKNavigation!, withError error: Error) {
        continuation?.resume(throwing: error)
        continuation = nil
    }
}
