import ChainRegistry
import CoreData
import Foundation
import Keystore_iOS
import StructuredConcurrency
import Testing
import TrUAPIHost
import WebKit
@testable import polkadot_app

/// A product's `chat.updateFeed` through the whole iOS host: the product SDK in a web view, the core's wire bridge
/// and dispatch, the core's feed rules, and the rust chat bridge on the chat store. Nothing here names a write: the
/// core decides each one, and the recorder lists every `readFeed` and `applyFeed` the core made.
@MainActor
@Suite(.serialized, .timeLimit(.minutes(2)))
struct ChatProductFeedEndToEndTests {
    @Test func aNewMessageIsReadThenWrittenAtTheIdTheCoreChose() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }

        #expect(try await product.post("m1", text: "hi") == "Applied")

        let stored = product.stored("m1")
        #expect(product.recorder.calls == [
            .read(ChatFeedRead(messageId: "m1", replyTo: nil)),
            .apply(.insert(storedId: stored, replyTo: nil), .committed)
        ])
        #expect(try await product.messages().map(\.messageId) == [stored])
        #expect(try await product.messages().map(\.content) == [.text("hi")])
    }

    /// The control: a host that does not serve the store gets no call, and the product an `Unsupported`.
    @Test func aHostThatDoesNotServeTheStoreAnswersUnsupported() async throws {
        let product = try await FeedProduct.open(servesFeed: false)
        defer { product.close() }

        #expect(try await product.post("m1", text: "hi") == "Unsupported")

        #expect(product.recorder.calls.isEmpty)
        #expect(try await product.messages().isEmpty)
    }

    @Test func aSecondNewMessageWithTheSameIdIsADuplicate() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        _ = try await product.post("m1", text: "first")
        product.recorder.reset()

        #expect(try await product.post("m1", text: "second") == "DuplicateMessage")

        #expect(product.recorder.calls == [.read(ChatFeedRead(messageId: "m1", replyTo: nil))])
        #expect(try await product.messages().map(\.content) == [.text("first")])
    }

    /// Both updates read the empty room before either writes: the recorder holds each read until both have
    /// answered. Both ask to insert. The store commits one, and finds the room changed for the other, which then
    /// reads the first message and is refused without a second insert.
    @Test func twoConcurrentNewMessagesWithOneIdStoreOne() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        product.recorder.holdReads(until: 2)

        let answers = try await product.postTwice("m1")

        let stored = product.stored("m1")
        let read = ChatFeedRead(messageId: "m1", replyTo: nil)
        let landed = ChatFeedMatches(pushed: ChatStoredMessage(storedId: stored, author: .product), bare: nil)
        let calls = product.recorder.calls
        #expect(answers.sorted() == ["Applied", "DuplicateMessage"])
        #expect(Array(calls.prefix(2)) == [.read(read), .read(read)])
        #expect(calls.dropFirst(2).map(\.write) == Array(repeating: .insert(storedId: stored, replyTo: nil), count: 2))
        #expect(calls.filter(\.isCommitted).count == 1)
        #expect(calls.compactMap(\.changed).map { $0?.target } == [landed])
        #expect(try await product.messages().map(\.messageId) == [stored])
        #expect(try await product.unreadMarks() == 1)
    }

    /// The core decides from what the store reads, so an edit of a message of the user is refused before any write.
    @Test func anEditOfAMessageOfTheUserIsRefusedWithoutAWrite() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        try await product.fixture.save(product.fixture.userMessage(.text("mine"), roomId: product.roomId, id: "u1"))

        #expect(try await product.edit("u1", text: "theirs") == "NotOwner")

        #expect(product.recorder.calls == [.read(ChatFeedRead(messageId: "u1", replyTo: nil))])
        #expect(try await product.messages().map(\.content) == [.text("mine")])
    }

    /// The same message lands between the read and the write: the write finds the room changed and writes nothing,
    /// and the core decides again from what the store answered.
    @Test func aMessageThatLandsAfterTheReadMakesTheWriteADuplicate() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        let stored = product.stored("m1")
        product.recorder.afterNextRead = { [recorder = product.recorder, roomId = product.roomId] in
            _ = try await recorder.wrapped.write(
                .insert(storedId: stored, replyTo: nil),
                of: .new(FeedProduct.message("m1", text: "landed")),
                roomId: roomId
            )
        }

        #expect(try await product.post("m1", text: "late") == "DuplicateMessage")

        let landed = ChatFeedMatches(pushed: ChatStoredMessage(storedId: stored, author: .product), bare: nil)
        #expect(product.recorder.calls.count == 2)
        #expect(product.recorder.calls.first == .read(ChatFeedRead(messageId: "m1", replyTo: nil)))
        guard case let .apply(write, .changed(current)) = product.recorder.calls.last else {
            Issue.record("the write did not find the room changed: \(product.recorder.calls)")
            return
        }
        #expect(write == .insert(storedId: stored, replyTo: nil))
        #expect(current?.target == landed)
        #expect(try await product.messages().map(\.content) == [.text("landed")])
    }

    /// The store may have committed a write whose answer the core did not get, so the core never writes it again.
    @Test func aWriteWhoseAnswerIsLostIsNotWrittenAgain() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        product.recorder.loseTheAnswerOfTheNextWrite()

        #expect(try await product.post("m1", text: "once") == "HostFailure")

        #expect(product.recorder.calls == [
            .read(ChatFeedRead(messageId: "m1", replyTo: nil)),
            .apply(.insert(storedId: product.stored("m1"), replyTo: nil), .committed)
        ])
        #expect(try await product.messages().map(\.content) == [.text("once")])
    }

    /// The quoted message lands between the read and the write: the first write finds the room changed, and the
    /// core writes again with the quote it can now resolve.
    @Test func aQuoteThatLandsAfterTheReadIsWrittenOnTheSecondWrite() async throws {
        let product = try await FeedProduct.open()
        defer { product.close() }
        let quoted = product.fixture.userMessage(.text("question"), roomId: product.roomId, id: "q1")
        product.recorder.afterNextRead = { [fixture = product.fixture] in try await fixture.save(quoted) }

        #expect(try await product.post("m2", text: "answer", replyTo: "q1") == "Applied")

        let stored = product.stored("m2")
        let read = ChatFeedRead(messageId: "m2", replyTo: "q1")
        #expect(product.recorder.calls.count == 3)
        #expect(product.recorder.calls.first == .read(read))
        #expect(product.recorder.calls.dropFirst().map(\.write) == [
            .insert(storedId: stored, replyTo: nil),
            .insert(storedId: stored, replyTo: "q1")
        ])
        #expect(product.recorder.calls.last?.isCommitted == true)
        try #expect(await Set(product.messages().map(\.messageId)) == ["q1", stored])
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

    static func open(servesFeed: Bool = true) async throws -> FeedProduct {
        let fixture = ProductRoomFixture(concurrencyMode: CoreDataConcurrencyPolicy.app)
        let bridge = await fixture.bridge()
        let recorder = RecordingFeedBridge(wrapping: bridge, servesFeed: servesFeed)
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
    func post(_ messageId: String, text: String, replyTo: String? = nil) async throws -> String {
        try await updateFeed(
            """
            { tag: "New", value: {
                messageId, origin: { participantId: "product" }, timestamp: 1700000000000n,
                body: { tag: "Text", value: { text } }, status: "Sent",
                reply: replyTo === null ? undefined : { messageId: replyTo },
                reactions: [], request: false,
            } }
            """,
            arguments: ["messageId": messageId, "text": text, "replyTo": replyTo ?? NSNull()]
        )
    }

    func edit(_ messageId: String, text: String) async throws -> String {
        try await updateFeed(
            #"{ tag: "Edited", value: { messageId, body: { tag: "Text", value: { text } }, editedAt: 1700000000500n } }"#,
            arguments: ["messageId": messageId, "text": text]
        )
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

    func stored(_ messageId: String) -> String {
        Chat.ProductMessageId.stored(messageId, in: fixture.chatId(roomId))
    }

    func messages() async throws -> [Chat.LocalMessage] {
        try await fixture.messages(roomId)
    }

    /// The unread marks of the store, which count toward the badge of the room.
    func unreadMarks() async throws -> Int {
        try await fixture.storageFacade.databaseService.performRead { context in
            try context.count(for: NSFetchRequest<CDChatUnreadMessage>(
                entityName: String(describing: CDChatUnreadMessage.self)
            ))
        }
    }

    static func message(_ messageId: String, text: String) -> ChatMessage {
        ChatMessage(
            messageId: messageId,
            origin: ChatMessageOrigin(participantId: "product"),
            timestamp: 1_700_000_000_000,
            body: .text(text: text),
            status: .sent,
            reply: nil,
            editedAt: nil,
            reactions: [],
            request: false
        )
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

/// The rust chat bridge as the core reaches it, with every feed call the core made listed in order. It decides
/// nothing and changes no answer; a test can run a write of its own once, after the next read has answered.
private final class RecordingFeedBridge: ChatHostBridge, @unchecked Sendable {
    enum Call: Equatable {
        case read(ChatFeedRead)
        case apply(ChatFeedWrite, ChatFeedApplyOutcome)

        var write: ChatFeedWrite? {
            if case let .apply(write, _) = self { write } else { nil }
        }

        var isCommitted: Bool {
            if case .apply(_, .committed) = self { true } else { false }
        }

        /// What a write that found the room changed read in its place.
        var changed: ChatFeedRoomSnapshot?? {
            if case let .apply(_, .changed(current)) = self { current } else { nil }
        }
    }

    let wrapped: RustChatExecutionBridge
    let servesFeed: Bool
    private let lock = NSLock()
    private var recorded: [Call] = []
    private var hook: (() async throws -> Void)?
    private var loseNextAnswer = false
    private var readGate: Rendezvous?

    init(wrapping wrapped: RustChatExecutionBridge, servesFeed: Bool) {
        self.wrapped = wrapped
        self.servesFeed = servesFeed
    }

    var calls: [Call] {
        lock.withLock { recorded }
    }

    /// Runs once, after the next read has answered and before the core gets the snapshot.
    var afterNextRead: (() async throws -> Void)? {
        get { lock.withLock { hook } }
        set { lock.withLock { hook = newValue } }
    }

    func reset() {
        lock.withLock { recorded = [] }
    }

    /// Holds each of the next `parties` reads, after its read transaction ended and before the core gets its
    /// snapshot, until all of them have read.
    func holdReads(until parties: Int) {
        lock.withLock { readGate = Rendezvous(parties: parties) }
    }

    /// The next write still commits, but the core gets an error in place of its answer.
    func loseTheAnswerOfTheNextWrite() {
        lock.withLock { loseNextAnswer = true }
    }

    func readFeed(roomId: String, read: ChatFeedRead) async throws -> ChatFeedRoomSnapshot? {
        let snapshot = try await wrapped.readFeed(roomId: roomId, read: read)
        let afterRead = lock.withLock {
            recorded.append(.read(read))
            defer { hook = nil }
            return hook
        }
        try await afterRead?()
        if let gate = lock.withLock({ readGate }), await !gate.arrive() {
            throw HostRejection.Rejected(reason: "the other reads did not reach the store")
        }
        return snapshot
    }

    func applyFeed(roomId: String, apply: ChatFeedApply) async throws -> ChatFeedApplyOutcome {
        let outcome = try await wrapped.applyFeed(roomId: roomId, apply: apply)
        let lost = lock.withLock {
            recorded.append(.apply(apply.write, outcome))
            defer { loseNextAnswer = false }
            return loseNextAnswer
        }
        if lost {
            throw HostRejection.Rejected(reason: "the answer of the write was lost")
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

/// A meeting point for a fixed number of parties. Each waits, without blocking a thread, until the last one arrives;
/// a party that arrives after them passes. `arrive` answers false for a party still waiting after ten seconds. The
/// bound only ends a test that would otherwise hang; it orders nothing.
private actor Rendezvous {
    private let parties: Int
    private var arrived = 0
    private var met = false
    private var waiting: [CheckedContinuation<Bool, Never>] = []

    init(parties: Int) {
        self.parties = parties
    }

    func arrive() async -> Bool {
        arrived += 1
        if arrived >= parties {
            open(met: true)
        }
        if met {
            return true
        }
        let deadline = Task { [weak self] in
            do {
                try await Task.sleep(for: .seconds(10))
            } catch {
                return
            }
            await self?.open(met: false)
        }
        defer { deadline.cancel() }
        return await withCheckedContinuation { waiting.append($0) }
    }

    private func open(met: Bool) {
        self.met = self.met || met
        waiting.forEach { $0.resume(returning: met) }
        waiting = []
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
