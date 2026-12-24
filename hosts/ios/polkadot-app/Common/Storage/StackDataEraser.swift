#if TESTNET_FEATURE
    import Foundation
    import WebKit

    /// Deletes what every stack keeps in files and in its products' web storage, for the factory reset.
    struct StackDataEraser {
        struct Container {
            let url: URL
            /// What a stack keeps there. The bundled stack's are beside files of the app itself.
            let directories: [String]
            /// The ones the process still has open for the running stack.
            let openDirectories: Set<String>
        }

        /// The reset drops the running stack's Core Data stores itself. Its core keeps its database open until the
        /// process ends, and its chain registry writes to the runtime cache, which holds nothing of the person's.
        static let containers = [
            Container(
                url: .applicationSupportDirectory,
                directories: ["truapi", "DotNsContent", "Products", "ChatUploads", "ChatDownloads"],
                openDirectories: ["truapi"]
            ),
            Container(
                url: SharedContainerGroup.containerURL,
                directories: ["CoreData"],
                openDirectories: ["CoreData"]
            ),
            Container(url: .cachesDirectory, directories: ["runtime"], openDirectories: ["runtime"])
        ]

        private let containers: [Container]
        private let running: StackStorage

        init(containers: [Container] = Self.containers, running: StackStorage = .current) {
            self.containers = containers
            self.running = running
        }

        /// Every stack but the bundled one that has files in `container`.
        static func named(in container: URL = .applicationSupportDirectory) throws -> [StackStorage] {
            do {
                return try FileManager.default
                    .contentsOfDirectory(
                        at: StackStorage.stacksDirectory(in: container),
                        includingPropertiesForKeys: nil
                    )
                    .map { StackStorage(name: $0.lastPathComponent) }
            } catch CocoaError.fileReadNoSuchFile {
                // There is no directory until a second stack has run.
                return []
            }
        }

        /// Goes on past a failure and returns what it could not delete.
        func eraseFiles() -> [Error] {
            containers.flatMap { container in
                var errors: [Error] = []
                var others: [URL] = []
                do {
                    others = try Self.named(in: container.url)
                        .filter { $0 != running }
                        .map { $0.directory(in: container.url) }
                } catch {
                    errors.append(error)
                }
                let known = Set([StackStorage(name: nil), running]).flatMap { stack in
                    container.directories
                        .filter { stack != running || !container.openDirectories.contains($0) }
                        .map { stack.directory(in: container.url).appendingPathComponent($0) }
                }

                return errors + (others + known).compactMap(Self.remove)
            }
        }

        /// Goes on past a failure and returns what it could not delete.
        @MainActor
        func eraseWebsiteData() async -> [Error] {
            for store in Set([WKWebsiteDataStore.default(), running.websiteDataStore]) {
                await store.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast)
            }

            var errors: [Error] = []
            for identifier in await WKWebsiteDataStore.allDataStoreIdentifiers
                where identifier != running.websiteDataStoreId {
                do {
                    try await WKWebsiteDataStore.remove(forIdentifier: identifier)
                } catch {
                    errors.append(error)
                }
            }
            return errors
        }
    }

    private extension StackDataEraser {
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
