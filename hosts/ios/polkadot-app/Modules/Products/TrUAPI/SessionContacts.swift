import Foundation

/// Fills the core's contacts bridge from the contact store while a Dashboard session is attached.
/// The bridge lives as long as the core, so a detach empties it: a factory reset may delete the store next.
final class SessionContacts: @unchecked Sendable {
    let bridge: AppContactsHostBridge

    private let dataProviderFactory: ChatContactDataProviderMaking
    private let logger: LoggerProtocol
    private let lock = NSLock()
    private var sessionId: UUID?
    private var observer: ContactsSnapshotObserver?

    init(
        bridge: AppContactsHostBridge,
        dataProviderFactory: ChatContactDataProviderMaking,
        logger: LoggerProtocol
    ) {
        self.bridge = bridge
        self.dataProviderFactory = dataProviderFactory
        self.logger = logger
    }

    func attach() {
        let attachedId = UUID()
        lock.withLock {
            sessionId = attachedId
            bridge.awaitSnapshot()
        }

        let attached = ContactsSnapshotObserver(
            dataProviderFactory: dataProviderFactory,
            logger: logger,
            onSnapshot: { [weak self] contacts in
                self?.take(contacts, from: attachedId)
            }
        )
        lock.withLock {
            guard sessionId == attachedId else { return }

            observer = attached
        }
    }

    func detach() {
        // Released outside the lock, which its last snapshot may be waiting for.
        let released = lock.withLock {
            defer { observer = nil }
            sessionId = nil
            bridge.update(contacts: [])
            return observer
        }
        withExtendedLifetime(released) {}
    }
}

private extension SessionContacts {
    /// A snapshot already on its way when its session detached is dropped.
    func take(_ contacts: [Chat.Contact], from deliveringId: UUID) {
        lock.withLock {
            guard sessionId == deliveringId else { return }

            bridge.update(contacts: contacts)
        }
    }
}
