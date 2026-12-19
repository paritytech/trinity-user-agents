#if targetEnvironment(simulator)
    import Foundation
    import Keystore_iOS
    import PolkadotUI
    import Products
    import Testing
    import TrUAPIHost
    import WebKit
    @testable import polkadot_app

    private let workerURL = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()
        .appendingPathComponent("../../../../playground/out/worker/index.js").standardizedFileURL
    private let peerWorkerURL = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent()
        .appendingPathComponent("../../../../playground/.next/product-worker/index.js").standardizedFileURL

    @MainActor
    struct HostStoredRoomWorkerTests {
        @Test(.enabled(if: ProcessInfo.processInfo.environment["PLAYGROUND_PRODUCT_PEERS"] == "1"), .timeLimit(.minutes(1)))
        func productRoomRoundTrip() async throws {
            let worker = try String(contentsOf: peerWorkerURL, encoding: .utf8)
            let sender = try await WorkerRun.peer(seed: 7)
            let receiver = try await WorkerRun.peer(seed: 8)
            do {
                try await sender.start(script: worker)
                try await receiver.start(script: worker)
                try await sender.exchangeMessages(with: receiver)
            } catch {
                await receiver.stop()
                await sender.stop()
                throw error
            }
            await receiver.stop()
            await sender.stop()
        }

        @Test(.timeLimit(.minutes(1)))
        func playgroundRoundTrip() async throws {
            let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: directory) }
            let product = try ProductId("test-\(UUID().uuidString.lowercased()).testnet")
            let worker = try String(contentsOf: workerURL, encoding: .utf8)
            let facade = UserDataStorageTestFacade()
            let provider = ProductChatStoreProvider(
                makeStore: {
                    try RustNativeProductRoomStore(handle: openChatStore(path: directory.appendingPathComponent("chat.sqlite3").path))
                },
                importer: LegacyProductRoomImporter(databaseService: facade.databaseService)
            )
            for restart in [false, true] {
                let store = try await provider.prepare().store
                let run = try WorkerRun(
                    product: product, provider: provider, store: store, directory: directory, facade: facade
                )
                do {
                    try await run.start(script: worker)
                    if restart {
                        try await run.checkRestartAndRecreate()
                    } else {
                        try await run.checkSetup()
                    }
                } catch {
                    await run.stop()
                    throw error
                }
                await run.stop()
                try await provider.closeForReset()
                provider.reset()
            }
        }
    }

    @MainActor
    private final class WorkerRun {
        let product: ProductId
        let store: RustNativeProductRoomStore
        let provider: ProductChatStoreProvider
        let facade: UserDataStorageTestFacade
        let runtime: TrUAPIHostRuntime
        let engine = RecordingWorkerEngine()
        let context = ProductWorkerContext()
        let handler: TrUAPIChatHandler
        let bot: ProductBot
        let webView: WKWebView
        let hostWindow: UIWindow
        private var execution: TrUAPIProductExecution?

        init(
            product: ProductId, provider: ProductChatStoreProvider, store: RustNativeProductRoomStore,
            directory: URL, facade: UserDataStorageTestFacade, seed: UInt8 = 7
        ) throws {
            self.product = product
            self.store = store
            self.provider = provider
            self.facade = facade
            let secret = Data(repeating: seed, count: 32)
            let config = try TrUAPIHostRuntimeProvider.makeRuntimeConfig(
                secret: secret, liteUsername: nil, databaseDirectory: directory.path,
                deviceEncryptionKey: nil, materialsEnabled: false
            )
            runtime = try TrUAPIHostRuntime(bridge: makeHostBridge(), runtimeConfig: config, workerEngine: engine)
            let installed = provider.install(on: runtime)
            try #require(installed)
            try runtime.activateLocalSession(secret: secret)
            handler = TrUAPIChatHandler(productId: product, runtimeProvider: SessionWorkerRuntime(runtime), context: context)
            bot = ProductBot(
                product: Product(id: product, name: "Test"), description: nil,
                runtime: handler, resolveImage: WidgetImageResolver { _ in nil }
            )
            let configuration = WKWebViewConfiguration()
            configuration.websiteDataStore = .nonPersistent()
            webView = WKWebView(frame: CGRect(x: -1, y: -1, width: 1, height: 1), configuration: configuration)
            webView.alpha = 0
            webView.isUserInteractionEnabled = false
            // Like the app's worker engine, keep the Worker's web view in a window so WebKit does not throttle it.
            let scene = try #require(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
            hostWindow = UIWindow(windowScene: scene)
            hostWindow.isHidden = false
            hostWindow.addSubview(webView)
        }

        /// Opens the worker the Chat session claims, as the app's web view host does.
        func start(script: String) async throws {
            let chat = ChatExtensionDiscoverContext(
                settings: InMemorySettingsManager(), storageFacade: facade, operationQueue: OperationQueue(),
                logger: Logger.shared, roomStoreProvider: provider
            )
            try await handler.start(messagingSupport: .init(bot: bot, context: chat))
            var attempts = engine.attempts.stream.makeAsyncIterator()
            let attempt = try #require(await attempts.next())
            let bridges = ExecutionPurpose.worker(chatMessaging: context.chat, attempt: attempt).makeBridges(
                dependencies: makeChatBridgeDependencies(productId: product),
                chatInstalled: provider.isInstalled
            )
            let execution = try attempt.openExecution(bridge: bridges.host, chat: bridges.chat)
            self.execution = execution
            bridges.host.attach(execution)
            context.chat.attach(execution)
            try TrUAPIHost.installProductScripts(into: webView, endpoint: execution.startWsBridge(bindPort: 0))
            webView.loadHTMLString("<html><body></body></html>", baseURL: URL(string: "http://localhost/"))
            for _ in 0 ..< 250 where webView.isLoading { try await Task.sleep(for: .milliseconds(20)) }
            try #require(!webView.isLoading)
            _ = try await webView.callAsyncJavaScript(script, arguments: [:], in: nil, contentWorld: .page)
            #expect(attempt.moduleStarted())
        }

        func stop() async {
            await handler.dispose()
            webView.stopLoading()
            webView.removeFromSuperview()
            hostWindow.isHidden = true
            execution?.close()
            runtime.shutdownProductWorkers()
        }

        func room(_ name: String) async throws -> Chat.LocalModel {
            let rooms = try await store.roomModels(productId: product.rawValue)
            return try #require(rooms.first { $0.roomMetadata?.name == name })
        }

        func messages(_ id: String) async throws -> [Chat.LocalMessage] {
            try await store.messages(productId: product.rawValue, roomId: id, afterOrder: nil, limit: nil)
        }

        func engine(for chatId: Chat.Id) -> ChatEngine {
            let unused = UnusedChatServices()
            return ChatEngine(
                chatId: chatId,
                chatRequestContext: ChatRequestEngineContext(
                    pendingRequest: nil, chatRequestStoreService: MockChatRequestStoreService(),
                    cancelService: unused, tokenProvider: unused, storageFacade: facade
                ),
                chatExtensionRegistry: SingleBotRegistry(bot: bot),
                messageProviderFactory: MockChatMessageDataProviderFactory(),
                chatProvider: MockChatContactDataProviderFactory(),
                storageFacade: facade,
                settings: InMemorySettingsManager(),
                leaveChatService: unused, blockUserService: unused, seenReceiptService: unused,
                roomStoreProvider: provider
            )
        }

        func send(_ text: String, expecting reply: String, replyingTo target: String? = nil) async throws {
            let control = try await room("TrUAPI Playground")
            let id = try #require(control.chatId.roomId)
            let engine = engine(for: control.chatId)
            let content: Chat.LocalMessage.Content = if let target {
                .reply(.init(messageId: target, ownContent: .init(text: text, attachments: nil)))
            } else {
                .text(text)
            }
            let stream = try await engine.subscribe()
            var iterator = stream.makeAsyncIterator()
            let snapshot = try await iterator.next()
            let before = try #require(snapshot).messages.count
            let screen = Task { try await iterator.next() }
            defer { screen.cancel() }
            try await engine.sendUserMessage(with: content)
            if target != nil {
                let refreshed = try await screen.value
                #expect(refreshed?.messages.contains { $0.content == content } == true)
            }
            screen.cancel()
            for _ in 0 ..< 200 {
                let rows = try await messages(id)
                if let index = rows.indices.dropFirst(before).first(where: { rows[$0].content == content }),
                   let response = rows.dropFirst(index + 1).first, case let .text(body) = response.content {
                    try #require(body.contains(reply), "Unexpected worker reply: \(body)")
                    return
                }
                try await Task.sleep(for: .milliseconds(30))
            }
            Issue.record("No Playground reply to \(text)")
        }

        func checkSetup() async throws {
            try await send("!echo once", expecting: "Echo: once")
            let control = try await room("TrUAPI Playground")
            let target = try #require(control.message?.messageId)
            try await send("!echo quoted", expecting: "Echo: quoted", replyingTo: target)
            try await send("!test-host-store setup", expecting: "host accepted")
            try await checkDeclarations()
            let created = try await room("Host Store Test")
            try await openLink(created.chatId)
            try await send("!test-host-store confirm setup", expecting: "setup confirmed")
            try await send("!test-host-store new", expecting: "host accepted")
            let test = try await room("Host Store Test")
            let id = try #require(test.chatId.roomId)
            #expect(test.unreadDisplayMessageCount == 1)
            #expect(try await messages(id).map(\.content) == [.text("Hello")])
            try await send("!test-host-store confirm new", expecting: "new confirmed")
            let engine = engine(for: test.chatId)
            let state = ChatInteractorState()
            let rows = try await messages(id)
            _ = await state.onMessagesUpdate(rows)
            let visible = rows.map(\.messageId)
            let perMessage = engine.reportsSeenPerMessage
            let hidden = await state.markAsSeen(messageIds: visible, shown: false, seenPerMessage: perMessage)
            #expect(hidden.isEmpty)
            let shown = await state.markAsSeen(messageIds: visible, shown: true, seenPerMessage: perMessage)
            try await engine.markAsSeen(messageIds: shown, reactionMessageIds: [])
            #expect(try await room("Host Store Test").unreadDisplayMessageCount == 0)
            try await send("!test-host-store confirm read", expecting: "read confirmed")
            try await send("!test-host-store edit", expecting: "host accepted")
            try await checkEdit(id)
            try await send("!test-host-store confirm edit", expecting: "edit confirmed")
            try await send("!test-host-store react", expecting: "host accepted")
            let reacted = try await messages(id)
            #expect(reacted.first?.reactions.map(\.emoji) == ["👍"])
            #expect(try await room("Host Store Test").hasIncomingReaction)
            _ = await state.onMessagesUpdate(reacted)
            let unread = await state.markAsSeen(messageIds: visible, shown: true, seenPerMessage: perMessage)
            #expect(unread.isEmpty)
            let targets = await state.reactionTargets(in: visible)
            try await engine.markAsSeen(messageIds: unread, reactionMessageIds: targets)
            #expect(try await !room("Host Store Test").hasIncomingReaction)
        }

        func openLink(_ id: Chat.Id) async throws {
            let navigator = RoomNavigator()
            let service = ChatOpenService(
                storageFacade: facade, moduleNavigator: navigator,
                remoteContactResolver: MockRemoteContactResolver(result: .success(nil)), roomStoreProvider: provider
            )
            try #require(service.handle(url: AppConfig.DeepLink.chat(id, force: false)))
            for _ in 0 ..< 100 where navigator.opened == nil { try await Task.sleep(for: .milliseconds(20)) }
            #expect(navigator.opened == id)
        }

        func checkEdit(_ id: String) async throws {
            let rows = try await messages(id)
            let model = await ChatInteractorState().onMessagesUpdate(rows)
            let originals = rows.filter(\.isIndependentMessageInChat)
            #expect(originals.map(\.content) == [.text("Hello")])
            let original = try #require(originals.first)
            #expect(model.latestEditByMessageId[original.messageId]?.newContent.text == "Updated")
            #expect(try await room("Host Store Test").message?.content == .text("Updated"))
        }

        func checkDeclarations() async throws {
            let test = try await room("Host Store Test")
            let compare = try await room("Host Store Compare")
            #expect(ChatListRows.apply(to: [compare, test]).first?.chatId == test.chatId)
            #expect(test.roomFooter == .card(messageType: "truapi-host-store-footer", payload: Data([1])))
            #expect(test.roomMetadata?.placeholder == "No messages yet")
        }

        func checkRestartAndRecreate() async throws {
            try await checkDeclarations()
            let test = try await room("Host Store Test")
            let id = try #require(test.chatId.roomId)
            try await checkEdit(id)
            try await send("!echo reopened", expecting: "Echo: reopened")
            let control = try await room("TrUAPI Playground")
            let history = try await messages(#require(control.chatId.roomId))
            #expect(history.filter { $0.content == .text("Echo: once") }.count == 1)
            #expect(history.filter { $0.content == .text("Echo: quoted") }.count == 1)
            let target = try #require(history.first { $0.content == .text("Echo: once") })
            #expect(history.contains { message in
                guard case let .reply(reply) = message.content else { return false }
                return reply.messageId == target.messageId && reply.ownContent.text == "!echo quoted"
            })
            try await send("!test-host-store confirm restart", expecting: "restart confirmed")
            try await send("!test-host-store delete-room", expecting: "host accepted")
            #expect(try await store.roomModel(productId: product.rawValue, roomId: id) == nil)
            try await send("!test-host-store confirm delete-room", expecting: "delete-room confirmed")
            try await send("!test-host-store recreate", expecting: "host accepted")
            let fresh = try await room("Host Store Test")
            #expect(fresh.roomMetadata?.placeholder == nil)
            #expect(fresh.roomFooter == .textInput)
            #expect(try await messages(#require(fresh.chatId.roomId)).isEmpty)
        }
    }

    private extension WorkerRun {
        static func peer(seed: UInt8) async throws -> WorkerRun {
            let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            let facade = UserDataStorageTestFacade()
            let provider = ProductChatStoreProvider(
                makeStore: {
                    try RustNativeProductRoomStore(handle: openChatStore(path: directory.appendingPathComponent("chat.sqlite3").path))
                },
                importer: LegacyProductRoomImporter(databaseService: facade.databaseService)
            )
            let store = try await provider.prepare().store
            return try WorkerRun(
                product: ProductId("test-\(UUID().uuidString.lowercased()).testnet"), provider: provider,
                store: store, directory: directory, facade: facade, seed: seed
            )
        }

        func conversation() async throws -> ProductKeptRoom {
            let name = "TrUAPI Playground · product conversation"
            for _ in 0 ..< 250 {
                let rooms = try await store.roomModels(productId: product.rawValue)
                if let id = rooms.first(where: { $0.roomMetadata?.name == name })?.chatId.roomId {
                    let opened = try await store.openProductKeptRoom(productId: product.rawValue, roomId: id)
                    let room = try #require(opened)
                    let initial = await room.windows.first { $0.readiness == .ready }
                    try #require(initial?.messages.isEmpty == true)
                    return room
                }
                try await Task.sleep(for: .milliseconds(20))
            }
            throw ChatEngineError.missingChat
        }

        func exchangeMessages(with peer: WorkerRun) async throws {
            let left = try await conversation()
            defer { left.close() }
            let right = try await peer.conversation()
            defer { right.close() }
            let sent = await left.send(text: "original", replyTo: nil)
            try #require(sent == .done)
            let incoming = await right.windows.first { $0.messages.count == 1 }
            let message = try #require(incoming?.messages.first)
            #expect(message.unread)
            right.markSeen([message.message.messageId])
            let read = await left.windows.first { $0.messages.first?.message.status == .read }
            #expect(read?.messages.first?.message.messageId == message.message.messageId)
            let replied = await right.send(text: "reply", replyTo: message.message.messageId)
            try #require(replied == .done)
            let reply = await left.windows.first { $0.messages.count == 2 }
            #expect(reply?.messages.last?.message.reply?.messageId == message.message.messageId)
            #expect(try await messages(left.ref.roomId).isEmpty)
            #expect(try await peer.messages(right.ref.roomId).isEmpty)
        }
    }

    /// The session's own runtime serves the Chat session's worker claims.
    private struct SessionWorkerRuntime: ProductWorkerRuntimeProviding {
        let runtime: TrUAPIHostRuntime

        init(_ runtime: TrUAPIHostRuntime) {
            self.runtime = runtime
        }

        func sharedRuntime() -> any ProductWorkerRuntime { runtime }
    }

    private struct UnusedChatServices: ChatRequestCancelServicing, APNSTokenProviding, LeaveChatServicing,
        BlockUserServicing, SeenReceiptSending {
        var currentToken: Data? { nil }
        func setDeviceToken(_: Data) { Issue.record("Unexpected token write") }
        func cancel(requestId _: String) async throws { Issue.record("Unexpected cancel") }
        func leaveChat(_: Chat.LocalModel) async throws { Issue.record("Unexpected native leave") }
        func leaveRustRoom(productId _: String, roomId _: String) async throws { Issue.record("Unexpected leave") }
        func blockUser(accountId _: Data) async throws { Issue.record("Unexpected block") }
        func unblockUser(accountId _: Data) async throws { Issue.record("Unexpected unblock") }
        func scheduleSeenReceipt(for _: Chat.Id) -> Task<Void, Never> {
            Issue.record("Product rooms do not send DM receipts")
            return Task {}
        }
    }

    @MainActor
    private final class RoomNavigator: ModuleNavigating {
        var opened: Chat.Id?
        func openChat(_ model: ChatOpenModel) {
            if case let .existingChat(id) = model { opened = id }
        }
        func presentModally(_: UIViewController) {}
        func openWallet(then _: @escaping @MainActor (UINavigationController, Bool) -> Void) {}
        func openProduct(page _: ProductPage) {}
        func presentProduct(page _: ProductPage) {}
        func openPocket() {}
        func openContactSearch() {}
        func openBackupSettings() {}
    }
#endif