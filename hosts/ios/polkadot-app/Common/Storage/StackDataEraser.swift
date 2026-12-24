#if TESTNET_FEATURE
    import Foundation
    import WebKit

    /// Deletes what the stacks the app is not running keep on disk, for the factory reset. Nothing has it open.
    struct StackDataEraser {
        struct Container {
            let url: URL
            /// What the bundled stack keeps right in the container, beside files of the app itself.
            let bundledDirectories: [String]
        }

        static let containers = [
            Container(
                url: .applicationSupportDirectory,
                bundledDirectories: ["truapi", "DotNsContent", "Products", "ChatUploads", "ChatDownloads"]
            ),
            Container(url: SharedContainerGroup.containerURL, bundledDirectories: ["CoreData"]),
            Container(url: .cachesDirectory, bundledDirectories: ["runtime"])
        ]

        private let containers: [Container]

        init(containers: [Container] = Self.containers) {
            self.containers = containers
        }

        /// Every stack but the bundled one that has files in Application Support.
        static func named(in container: URL = .applicationSupportDirectory) -> [StackStorage] {
            directories(in: StackStorage.stacksDirectory(in: container))
                .map { StackStorage(name: $0.lastPathComponent) }
        }

        /// Goes on past a failure and returns what it could not delete.
        func eraseFiles(except running: StackStorage) -> [Error] {
            containers.flatMap { container in
                var erased = Self.directories(in: StackStorage.stacksDirectory(in: container.url))
                    .filter { $0.lastPathComponent != running.name }

                if running.name != nil {
                    erased += container.bundledDirectories.map { container.url.appendingPathComponent($0) }
                }

                return erased.compactMap(Self.remove)
            }
        }

        @MainActor
        static func eraseWebsiteData(except running: StackStorage) async throws {
            if running.name != nil {
                await WKWebsiteDataStore.default().removeData(
                    ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(),
                    modifiedSince: .distantPast
                )
            }

            for identifier in await WKWebsiteDataStore.allDataStoreIdentifiers
                where identifier != running.websiteDataStoreId {
                try await WKWebsiteDataStore.remove(forIdentifier: identifier)
            }
        }
    }

    private extension StackDataEraser {
        /// None when `parent` does not exist, which is so until a second stack has run.
        static func directories(in parent: URL) -> [URL] {
            (try? FileManager.default.contentsOfDirectory(at: parent, includingPropertiesForKeys: nil)) ?? []
        }

        static func remove(_ url: URL) -> Error? {
            do {
                try FileManager.default.removeItem(at: url)
                return nil
            } catch CocoaError.fileNoSuchFile {
                return nil
            } catch {
                return error
            }
        }
    }
#endif
