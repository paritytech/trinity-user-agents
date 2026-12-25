#if TESTNET_FEATURE
    import Foundation
    import Products
    import WebKit

    /// Deletes what every stack keeps in files, in its cache of content hashes and in its products' web storage, for the
    /// factory reset. Logs what it could not delete and goes on.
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
                directories: [
                    TrUAPIHostRuntimeProvider.coreDatabaseDirectoryName,
                    DotNsContentStorage.directoryName,
                    FileChatScriptStorage.directoryName,
                    AttachmentStore.uploadsDirectoryName,
                    AttachmentStore.downloadsDirectoryName
                ],
                openDirectories: [TrUAPIHostRuntimeProvider.coreDatabaseDirectoryName]
            ),
            Container(
                url: SharedContainerGroup.containerURL,
                directories: [StackStorage.coreDataDirectoryName],
                openDirectories: [StackStorage.coreDataDirectoryName]
            ),
            Container(
                url: .cachesDirectory,
                directories: [ChainRegistryFactory.runtimeDirectoryName],
                openDirectories: [ChainRegistryFactory.runtimeDirectoryName]
            )
        ]

        private let containers: [Container]
        private let running: StackStorage
        private let logger: LoggerProtocol

        init(containers: [Container] = Self.containers, running: StackStorage = .current, logger: LoggerProtocol) {
            self.containers = containers
            self.running = running
            self.logger = logger
        }

        /// The bundled stack, the running one and every other one with files in `container`.
        func stacks(in container: URL = .applicationSupportDirectory) -> Set<StackStorage> {
            var stacks: Set<StackStorage> = [.bundled, running]
            do {
                let directories = try FileManager.default.contentsOfDirectory(
                    at: StackStorage.stacksDirectory(in: container),
                    includingPropertiesForKeys: nil
                )
                stacks.formUnion(directories.map { StackStorage(name: $0.lastPathComponent) })
            } catch CocoaError.fileReadNoSuchFile {
                // There is no directory until a second stack has run.
            } catch {
                logger.error("Failed to list the stacks to reset: \(error)")
            }
            return stacks
        }

        /// Goes before ``eraseFiles()``, which deletes the directories that name the other stacks.
        func eraseContentHashes() {
            for stack in stacks() {
                ContentHashCache(stack: stack).clearAll()
            }
        }

        func eraseFiles() {
            for container in containers {
                for directory in stacks(in: container.url).flatMap({ directories(of: $0, in: container) })
                    where FileManager.default.fileExists(atPath: directory.path) {
                    do {
                        try FileManager.default.removeItem(at: directory)
                    } catch {
                        logger.error("Failed to delete a stack's files: \(error)")
                    }
                }
            }
        }

        @MainActor
        func eraseWebsiteData() async {
            for store in Set([WKWebsiteDataStore.default(), running.websiteDataStore]) {
                await store.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast)
            }

            for identifier in await WKWebsiteDataStore.allDataStoreIdentifiers
                where identifier != running.websiteDataStoreId {
                do {
                    try await WKWebsiteDataStore.remove(forIdentifier: identifier)
                } catch {
                    logger.error("Failed to delete a stack's web storage: \(error)")
                }
            }
        }
    }

    private extension StackDataEraser {
        /// A stack that is neither bundled nor running loses its whole directory.
        func directories(of stack: StackStorage, in container: Container) -> [URL] {
            let directory = stack.directory(in: container.url)
            guard stack == .bundled || stack == running else { return [directory] }

            return container.directories
                .filter { stack != running || !container.openDirectories.contains($0) }
                .map { directory.appendingPathComponent($0) }
        }
    }
#endif
