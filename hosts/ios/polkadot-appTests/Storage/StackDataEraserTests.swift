#if TESTNET_FEATURE
    import Foundation
    import Testing

    @testable import polkadot_app

    struct StackDataEraserTests {
        @Test(
            "the reset deletes every stack's files, but nothing the running one has open or the app itself keeps",
            arguments: [StackStorage.bundled, .imported]
        )
        func erasesFiles(running: StackStorage) throws {
            let container = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
            defer { try? FileManager.default.removeItem(at: container) }
            let eraser = StackDataEraser(
                containers: [.init(url: container, directories: ["open", "closed"], openDirectories: ["open"])],
                running: running,
                logger: StubLogger()
            )
            let logs = container.appendingPathComponent("Logs")
            let files = [StackStorage.bundled, .imported, .otherImported].flatMap { stack in
                ["open", "closed"].map { stack.directory(in: container).appendingPathComponent($0) }
            }
            for directory in files + [logs] {
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
            }
            #expect(eraser.stacks(in: container) == [.bundled, .imported, .otherImported])

            eraser.eraseFiles()

            let left = (files + [logs]).map(\.path).filter { FileManager.default.fileExists(atPath: $0) }
            #expect(left == [running.directory(in: container).appendingPathComponent("open").path, logs.path])
            #expect(eraser.stacks(in: container) == [.bundled, running])
        }
    }
#endif
