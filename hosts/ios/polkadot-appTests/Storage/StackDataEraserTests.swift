#if TESTNET_FEATURE
    import Foundation
    import Products
    import TrUAPIHost
    import Testing
    import WebKit

    @testable import polkadot_app

    struct StackDataEraserTests {
        private static let bundled = StackStorage(name: nil)
        private static let imported = StackStorage(name: "stack-0123456789abcdef0123456789abcdef")
        private static let other = StackStorage(name: "stack-fedcba9876543210fedcba9876543210")

        @Test("the reset deletes every stack's files, but nothing the running one has open or the app itself keeps")
        func erasesFiles() throws {
            for running in [Self.bundled, Self.imported] {
                let container = temporaryDirectory()
                defer { try? FileManager.default.removeItem(at: container) }
                let eraser = StackDataEraser(
                    containers: [.init(url: container, directories: ["open", "closed"], openDirectories: ["open"])],
                    running: running
                )
                let logs = container.appendingPathComponent("Logs")
                let files = [Self.bundled, Self.imported, Self.other].flatMap { stack in
                    ["open", "closed"].map { stack.directory(in: container).appendingPathComponent($0) }
                }
                for directory in files + [logs] {
                    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                }

                #expect(eraser.eraseFiles().isEmpty)

                let left = (files + [logs]).map(\.path).filter { FileManager.default.fileExists(atPath: $0) }
                #expect(left == [running.directory(in: container).appendingPathComponent("open").path, logs.path])
                #expect(try StackDataEraser.named(in: container) == [running].filter { $0.name != nil })
            }
        }

        /// Uses where these stores really put their data, so one that moves fails here.
        @Test("the reset deletes from where the stores keep their files")
        func eraserCoversTheStores() throws {
            let erased = Set(StackDataEraser.containers.flatMap { container in
                container.directories.map { container.url.appendingPathComponent($0).path }
            })
            let support = StackStorage.current.applicationSupportDirectory
            let uploads = try #require(AttachmentStore.uploads()?.fileURL(for: "file"))
            let downloads = try #require(AttachmentStore.dowloads()?.fileURL(for: "file"))

            #expect(try erased.contains(TrUAPIHostRuntimeProvider.coreDatabaseDirectory()))
            #expect(erased.contains(StackStorage.current.coreDataDirectory.path))
            #expect(erased.contains(uploads.deletingLastPathComponent().path))
            #expect(erased.contains(downloads.deletingLastPathComponent().path))

            let container = temporaryDirectory()
            defer { try? FileManager.default.removeItem(at: container) }
            try DotNsContentStorage(applicationSupport: container).saveContent(contentHash: "abcd") { writer in
                try writer("index.html") { sink in try sink(Data([1])) }
            }
            try FileChatScriptStorage(applicationSupport: container)
                .saveScript(productId: ProductId("product.dot"), content: "script")
            let productDirectories = try FileManager.default.contentsOfDirectory(atPath: container.path)
            #expect(Set(productDirectories) == ["DotNsContent", "Products"])
            for directory in productDirectories {
                #expect(erased.contains(support.appendingPathComponent(directory).path))
            }
        }

        @Test("the reset deletes the web store of a stack that is not running")
        @MainActor
        func erasesWebsiteData() async throws {
            let identifier = try #require(Self.other.websiteDataStoreId)
            try await keepCookie(in: identifier)
            #expect(await WKWebsiteDataStore.allDataStoreIdentifiers.contains(identifier))

            let errors = await StackDataEraser(running: Self.bundled).eraseWebsiteData()

            #expect(errors.isEmpty)
            #expect(await !WKWebsiteDataStore.allDataStoreIdentifiers.contains(identifier))
        }
    }

    private extension StackDataEraserTests {
        /// Lets go of the store on return, because WebKit refuses to delete one in use.
        @MainActor
        func keepCookie(in identifier: UUID) async throws {
            let cookie = try #require(HTTPCookie(properties: [
                .domain: "product.dot", .path: "/", .name: "name", .value: "value",
                .expires: Date.distantFuture
            ]))
            await WKWebsiteDataStore(forIdentifier: identifier).httpCookieStore.setCookie(cookie)
        }

        func temporaryDirectory() -> URL {
            FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        }
    }
#endif
