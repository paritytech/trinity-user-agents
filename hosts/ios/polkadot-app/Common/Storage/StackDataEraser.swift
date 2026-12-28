#if TESTNET_FEATURE
    import Foundation
    import Products
    import WebKit

    /// Deletes what every stack keeps in files, in its cache of content hashes and in its products' web storage, for
    /// the factory reset. Logs what it could not delete and goes on.
    struct StackDataEraser {
        struct Container {
            let url: URL
            /// What a stack keeps there that the process does not hold open. The bundled stack's are beside files of
            /// the app itself.
            var closedDirectories: [String] = []
            /// What the process holds open for the running stack, so the reset leaves it there.
            let openDirectories: [String]
        }

        /// The reset drops the running stack's Core Data stores itself. Its core still has its database open, and its
        /// chain registry writes to the runtime cache, which holds nothing of the person's.
        static let containers = [
            Container(
                url: .applicationSupportDirectory,
                closedDirectories: [
                    DotNsContentStorage.directoryName,
                    FileChatScriptStorage.directoryName,
                    AttachmentStore.uploadsDirectoryName,
                    AttachmentStore.downloadsDirectoryName
                ],
                openDirectories: [TrUAPIHostRuntimeProvider.coreDatabaseDirectoryName]
            ),
            Container(
                url: SharedContainerGroup.containerURL,
                openDirectories: [StackStorage.coreDataDirectoryName]
            ),
            Container(
                url: .cachesDirectory,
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

        func erase() async {
            // Before the files, whose directories name the other stacks.
            eraseContentHashes()
            eraseFiles()
            await eraseWebsiteData()
        }

        func eraseFiles() {
            for directory in containers.flatMap(directories(in:)) {
                do {
                    try FileManager.default.removeItem(at: directory)
                } catch CocoaError.fileNoSuchFile {
                    // The stack has kept nothing there.
                } catch {
                    logger.error("Failed to delete a stack's files: \(error)")
                }
            }
        }
    }

    private extension StackDataEraser {
        func eraseContentHashes() {
            for stack in stacks() {
                ContentHashCache(stack: stack).clearAll()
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

        /// What to delete in `container`. A stack that is neither bundled nor running loses its whole directory.
        func directories(in container: Container) -> [URL] {
            stacks(in: container.url).flatMap { stack in
                let directory = stack.directory(in: container.url)
                let names: [String]
                switch stack {
                case running: names = container.closedDirectories
                case .bundled: names = container.closedDirectories + container.openDirectories
                default: return [directory]
                }
                return names.map { directory.appendingPathComponent($0) }
            }
        }
    }
#endif
