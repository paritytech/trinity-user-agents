// TrUAPIHost - iOS host adapter.
//
// The Rust core (compiled to `libtruapi`, surfaced through UniFFI in the
// sibling `truapi.swift` file) owns wire decoding, request
// routing, subscription lifecycle, and platform trait dispatch.
//
// This file exposes the process-owned `TrUAPIHostRuntime`, its independently
// scoped `TrUAPIProductExecution` connections, and the
// `LocalhostBridgeBootstrap` helper used to publish an execution's WS endpoint.
//
// Products running inside a `WKWebView` connect to the Rust core via the
// localhost WebSocket bridge. The bootstrap publishes its endpoint in
// `window.__truapi_localhost` for the shared container to consume.

import Foundation
import UIKit

/// Package metadata.
public enum TrUAPIHost {
    public static let version = "0.1.0"
}

/// Bootstrap helper for the native localhost WebSocket bridge that a product
/// execution starts.
public enum LocalhostBridgeBootstrap {
    /// Publishes the WebSocket endpoint for the product's SDK.
    /// Inject at document start, before the container and product scripts.
    public static func script(port: UInt16, token: String) -> String {
        localhostBridgeBootstrapScript(port: port, token: token)
    }
}

/// Product-scoped key-value storage provided by the embedding host.
///
/// Every key names the product that owns the value; a backend that keeps one
/// store per product finds that owner with ``productStorageKeyOwner(key:)``.
public protocol HostStorageBackend: AnyObject, Sendable {
    func read(key: String) throws -> Data?
    func write(key: String, value: Data) throws
    func clear(key: String) throws
    /// Every stored key that starts with `prefix`, in any order. `prefix`
    /// names one product, so a backend that keeps one store per product lists
    /// that product's store.
    func keys(prefix: String) throws -> [String]
}

/// Core-owned host-private storage backend. Keys are SCALE-encoded
/// `truapi::platform::CoreStorageKey` values, so embedders can persist them
/// opaquely or decode them to choose a secure backing store per slot.
public protocol HostCoreStorageBackend: AnyObject, Sendable {
    /// Stable identity of the physical store and namespace, shared by every
    /// adapter that accesses it. Distinct stores must have distinct identities.
    /// The SDK serializes complete reads, writes, clears and compare/exchanges;
    /// backend methods must complete persistence before returning.
    var storageIdentifier: String { get }
    func read(key: Data) throws -> Data?
    func write(key: Data, value: Data) throws
    func clear(key: Data) throws
    func keys() throws -> [Data]
}

public extension HostCoreStorageBackend {
    func keys() throws -> [Data] {
        throw HostRejection.Rejected(reason: "core storage enumeration unsupported")
    }
}

/// Host-private immutable attachment custody. These async callbacks may present
/// trusted native UI; source/export handles and bytes must never reach a guest.
/// Empty selection or a nil export denotes user cancellation, not unavailability.
public protocol NativeChatFilesHost: AnyObject, Sendable {
    func pickChatFiles(request: NativeChatFilePickRequest) async throws -> [NativeChatPickedFile]
    func readChatFile(sourceId: String, offset: UInt64, length: UInt32) async throws -> Data
    func releaseChatFile(sourceId: String) async throws
    func beginChatFileExport(request: NativeChatFileExportRequest) async throws -> String?
    func writeChatFileExport(exportId: String, offset: UInt64, data: Data) async throws
    func finishChatFileExport(exportId: String) async throws
    func cancelChatFileExport(exportId: String) async throws
}

public extension NativeChatFilesHost {
    func pickChatFiles(request: NativeChatFilePickRequest) async throws -> [NativeChatPickedFile] {
        throw HostRejection.Rejected(reason: "native Chat files unavailable")
    }
    func readChatFile(sourceId: String, offset: UInt64, length: UInt32) async throws -> Data {
        throw HostRejection.Rejected(reason: "native Chat files unavailable")
    }
    func releaseChatFile(sourceId: String) async throws {
        throw HostRejection.Rejected(reason: "native Chat files unavailable")
    }
    func beginChatFileExport(request: NativeChatFileExportRequest) async throws -> String? {
        throw HostRejection.Rejected(reason: "native Chat files unavailable")
    }
    func writeChatFileExport(exportId: String, offset: UInt64, data: Data) async throws {
        throw HostRejection.Rejected(reason: "native Chat files unavailable")
    }
    func finishChatFileExport(exportId: String) async throws {
        throw HostRejection.Rejected(reason: "native Chat files unavailable")
    }
    func cancelChatFileExport(exportId: String) async throws {
        throw HostRejection.Rejected(reason: "native Chat files unavailable")
    }
}

/// Optional process-wide native wallet custody, supplied at runtime construction.
/// Omit only when the built-in Rust wallet owns custody. Keep a registered native
/// wallet installed while locked or unavailable; failures never permit fallback.
public protocol NativeCoinageHost: AnyObject, Sendable {
    /// Host-private operation. Never expose requests, bearer memos, or raw native
    /// errors to products or logs. Return sanitized operation failures as values.
    func nativeCoinage(request: NativeCoinageRequest) async throws -> NativeCoinageResponse
}

/// One process-wide transaction and notification boundary for all native cores.
/// Synchronous backing-store calls cannot be abandoned halfway through a CAS,
/// even when UniFFI cancels the Swift task awaiting that callback.
private final class CoreStorageCoordinator: @unchecked Sendable {
    static let shared = CoreStorageCoordinator()

    private struct Slot: Hashable {
        let store: String
        let key: Data
    }
    private struct Registration {
        weak var execution: TrUAPIProductExecution?
        let group: UUID
        let store: String
        let productId: ProductId
    }
    private let lock = NSLock()
    private var slots: [Slot: NSLock] = [:]
    private var executions: [UUID: Registration] = [:]
    private var refreshes: [UUID: Task<Void, Error>] = [:]

    func transaction<T>(store: String, key: Data, _ body: () throws -> T) rethrows -> T {
        let slot = Slot(store: store, key: key)
        lock.lock()
        let gate: NSLock
        if let existing = slots[slot] { gate = existing }
        else { gate = NSLock(); slots[slot] = gate }
        lock.unlock()
        gate.lock()
        defer { gate.unlock() }
        return try body()
    }

    func register(_ execution: TrUAPIProductExecution, id: UUID, group: UUID,
                  store: String, productId: ProductId) {
        lock.lock(); defer { lock.unlock() }
        executions[id] = Registration(execution: execution, group: group, store: store, productId: productId)
    }

    func unregister(id: UUID, group: UUID) {
        lock.lock(); defer { lock.unlock() }
        executions.removeValue(forKey: id)
        if !executions.values.contains(where: { $0.group == group }) {
            refreshes.removeValue(forKey: group)
        }
    }

    private func isRegistered(_ execution: TrUAPIProductExecution) -> Bool {
        lock.lock(); defer { lock.unlock() }
        return executions[execution.registrationId]?.execution != nil
    }

    static func isMediaPermission(_ request: PermissionAuthorizationRequest) -> Bool {
        switch request {
        case .calling, .device(.camera), .device(.microphone): return true
        default: return false
        }
    }

    func changed(key: Data, store: String, origin: UUID, bridge: HostBridge) {
        guard let description = try? nativeDescribeCoreStorageKey(encoded: key),
              case let .product(productId)? = description.owner, let request = description.permissionRequest,
              Self.isMediaPermission(request) else { return }
        lock.lock()
        var targets: [UUID: [TrUAPIProductExecution]] = [:]
        for registration in executions.values {
            guard registration.store == store,
                  registration.productId == productId, let execution = registration.execution else { continue }
            targets[registration.group, default: []].append(execution)
        }
        let previous = refreshes[origin]
        // Never wait for or reenter a Rust core from its storage notification.
        // A shared runtime needs one refresh; its core owns the entire registry.
        let refresh = Task<Void, Error>.detached { [targets] in
            // CAS enqueues while still holding this slot. Refresh only after
            // its complete write-and-notify critical section has been released.
            self.transaction(store: store, key: key) {}
            if let previous { _ = try? await previous.value }
            var failed = false
            for group in targets.values {
                guard let execution = group.first(where: { self.isRegistered($0) }) else { continue }
                do {
                    try await execution.refreshPermissionAuthorization(request: request)
                } catch {
                    let active = group.filter { self.isRegistered($0) }
                    guard !active.isEmpty else { continue }
                    // The core fences only this exact product/permission scope
                    // before returning an unreadable-policy error.
                    bridge.onCoreLog(marker: "permission_refresh_failed", detail: "Permission refresh failed")
                    failed = true
                }
            }
            if failed { throw HostRejection.Rejected(reason: "Permission refresh failed") }
        }
        if executions.values.contains(where: { $0.group == origin }) {
            refreshes[origin] = refresh
        }
        lock.unlock()
    }

    func pendingRefresh(group: UUID) -> Task<Void, Error>? {
        lock.lock(); defer { lock.unlock() }
        return refreshes[group]
    }
}

/// Host-side callback bundle that the Rust core invokes for capabilities the
/// native shell owns. The permission split mirrors the Rust `Permissions`
/// trait:
///
///   * ``devicePermission(product:request:)`` handles OS-scoped grants
///     (camera, mic, location).
///   * ``remotePermission(product:request:)`` handles per-product capability
///     bundles.
///
/// Callbacks can run on the shared background bridge executor.
/// Async callbacks must suspend while waiting for a decision; blocking their
/// thread stalls other TrUAPI traffic. Synchronous callbacks must return promptly.
/// Run UI work on the main actor, for example with `await MainActor.run { ... }`.
public protocol HostBridge: NativeChatFilesHost {
    /// Lifecycle logger. Marker is a stable slug, detail is free-form.
    func onCoreLog(marker: String, detail: String)

    /// Structured lifecycle fact. Marker is the same stable slug
    /// ``onCoreLog(marker:detail:)`` carries, and each attribute is a key the
    /// core names with a label, a count or a condition under it. Hand these to
    /// the reporter as attributes, so a marker can be grouped and filtered by
    /// what it carries. Every marker here is listed in the table
    /// `coreMarkers()` returns, and its class decides what the host may do
    /// with it, exactly as for a log line.
    func onCoreEvent(marker: String, attributes: [CoreAttribute])

    /// Open a URL in the system browser, suspending for any approval on the main actor.
    func navigateTo(url: String) async throws

    /// Cover (`true`) or uncover (`false`) the card under this execution's page. Answers
    /// `.notPresented` when the product is not under its card and `.userMoving` while the user
    /// moves the card. Defaults to `.unsupported`, so an app without cards says so.
    func setExpandedCardCovered(covered: Bool) async throws -> ExpandedCardCoverOutcome

    /// Turn this execution's expanded card so `side` is up. Answers `.noBack` when the card
    /// has no back to show, and the cover call's outcomes otherwise, without waiting for the
    /// animation. Defaults to `.unsupported`, so an app that cannot turn cards says so.
    func turnExpandedCard(side: PocketCardSide) async throws -> ExpandedCardTurnOutcome

    /// Deliver a push notification (`HostPushNotificationRequest`)
    /// and return the host-assigned notification id. Run any UI work on the main actor.
    func pushNotification(request: HostPushNotificationRequest) async throws -> UInt32

    /// Cancel a previously scheduled notification id.
    func cancelNotification(id: UInt32) throws

    /// Resident bridge: current host scope even with products closed.
    /// Product bridge: immutable verified artifact/account scope captured at execution creation.
    func receiverAuthority(productId: String) async throws -> ReceivingAuthority?
    /// Request receiving consent separately from OS notification permission.
    func receiverConsent(authority: ReceivingAuthority, watches: [ReceivingWatch]) async throws -> Bool
    /// Wake synchronization without waiting for a provider or network.
    func receiverChanged() async throws
    /// Forward to the sole receiving owner, or return nil to use the native engine.
    func receiverCommand(productId: String, action: UInt8, payload: Data) async throws -> Data?

    /// Non-consuming ordered batch (at most 32), bound to the verified execution.
    /// Must not enroll receiving or request notification permission.
    func activationEvents() async throws -> [NotificationActivation]
    /// Idempotently acknowledge one sequence, never a notification id or range.
    func acknowledgeActivation(sequence: UInt64) async throws

    /// Prompt for a device-level permission `product` requested on the main
    /// actor, suspending until the user decides. Preserve the approval lifetime.
    func devicePermission(
        product: ProductExecutionConfig,
        request: HostDevicePermissionRequest
    ) async throws -> PermissionDecision

    /// Report the OS status of a device capability without prompting. Answer
    /// from the platform's authorization APIs, for example
    /// `AVCaptureDevice.authorizationStatus(for:)` or
    /// `UNUserNotificationCenter.getNotificationSettings`.
    ///
    /// The core calls this before every device-permission request and status
    /// read, so it must not show UI. A capability your app has no OS gate for
    /// answers `.notApplicable`, which leaves the stored product decision
    /// governing. Defaults to `.notApplicable`, so an app that does not
    /// implement it keeps today's behaviour.
    func devicePermissionStatus(request: HostDevicePermissionRequest) async throws
        -> DevicePermissionStatus

    /// Prompt for a remote permission bundle `product` requested on the main
    /// actor, suspending until the user decides.
    func remotePermission(
        product: ProductExecutionConfig,
        request: RemotePermission
    ) async throws -> PermissionDecision

    /// Observe an auth state change, in transition order: render `.pairing` as
    /// the pairing QR UI, `.connected`/`.disconnected` as the account badge,
    /// and `.loginFailed` as a retryable error, unless its `kind` is
    /// `.noFreeAllowanceSlots`, which is unlikely to succeed before the period
    /// rolls over, so retry should not be the primary action. A pairing host's
    /// session activation reports its outcome even
    /// when it is the default `.disconnected`, so a host that awaits activation
    /// before routing never has to read silence as "signed out"; every other
    /// emission, and every emission on a host role that has no session
    /// activation, happens only when the state actually changes.
    /// Invoked on the dispatcher thread; hand the state to the main thread and
    /// return promptly.
    func authStateChanged(state: AuthState)

    /// Open a JSON-RPC chain connection and return a host-assigned id, or nil if unsupported.
    func chainConnect(genesisHash: Data) throws -> UInt32?

    /// Exact WSS endpoint strings from trusted, current Bulletin configuration.
    /// An unconfigured host returns an empty list.
    func allowedHopEndpoints(bulletinGenesisHash: Data) async throws -> [String]

    /// Recheck the exact endpoint against live trusted configuration before
    /// dialing. Returns nil when HOP is unavailable. The returned id shares
    /// chainSend/chainClose and notifyChainResponse/notifyChainClosed.
    func hopConnect(bulletinGenesisHash: Data, endpoint: String) throws -> UInt32?

    /// Send one JSON-RPC request on a native chain connection.
    func chainSend(connectionId: UInt32, request: String) throws

    /// Close a native chain connection.
    func chainClose(connectionId: UInt32) throws

    /// Confirm one user-reviewed core action before it continues.
    func confirmUserAction(review: UserConfirmationReview) async throws -> Bool

    /// Preserve the selected lifetime for identity and account access consent.
    func confirmPermission(review: UserConfirmationReview) async throws -> PermissionDecision

    /// Return the current preimage value for `key`, or nil for a miss.
    func lookupPreimage(key: Data) async throws -> Data?

    /// Exact-name AccountId32 candidates from this host's configured authenticated
    /// identity service. The core verifies ownership and the People Chat key.
    func identityUsernameCandidates(username: String, peopleChainGenesisHash: Data) async throws -> [Data]

    /// Return the current host theme. Hosts with no named themes report
    /// `ThemeName.default`.
    func currentTheme() throws -> HostThemeSubscribeItem

    /// Return the language this host presents its interface in, as a BCP 47
    /// tag. Hosts with no in-app language picker report the system language.
    func currentLocale() throws -> HostLocaleSubscribeItem

    /// Format timestamps using the requested language and time zone.
    func localizeTimestamps(request: HostLocaleLocalizeTimestampsRequest) async throws
        -> HostLocaleLocalizeTimestampsResponse

    /// Answer a feature-support query. Invoked on the dispatcher thread; must
    /// return promptly.
    func featureSupported(request: HostFeatureSupportedRequest) async throws -> Bool

    /// The chains this host builds as V5 general transactions, each with its
    /// transaction extension pipeline; every other chain is built as V4. The
    /// core builds its own extrinsics the same way. Defaults to none.
    func transactionExtensionVersions() async throws -> ExtensionVersionMap

    /// The product's worker crashed `crashes` times in a row while it was
    /// needed: tell the user that product is not working. The core keeps
    /// starting it again, waiting longer each time, so this needs no answer.
    /// Can arrive on any thread. Defaults to a no-op.
    func workerCrashing(productId: ProductId, crashes: UInt32)


    /// A device finished pairing with this signing host.
    ///
    /// The core has no chat of its own, so announcing the new device to the
    /// user's existing contacts is the host's to do. At least once per
    /// pairing, and the host keeps its own record of which devices it has
    /// already seen: a resumed pairing reports nothing and the core has no
    /// list to replay. Arrives on the thread answering the handshake, while
    /// the pairing call is still running: hand the device off rather than
    /// announcing it inline. Defaults to a no-op for a host that answers no
    /// pairing.
    func devicePaired(device: PairedSsoPeer)

    /// Whether the core has durable transactions still awaiting a verdict.
    /// While `pending` is true, keep a background task running that awaits
    /// ``TrUAPIHostRuntime/runDurableRecovery()``; false means nothing needs
    /// it. Reported on change, starting with the state the runtime finds at
    /// launch. The runtime delivers it on a core thread. Hand it off without
    /// blocking that thread. Defaults to a no-op
    /// for a host that runs no durable work.
    func durableWorkChanged(pending: Bool)

    /// The 32-byte id of the current app installation, created on first use.
    /// NFT purse item keys are derived under it, so it must be the id the
    /// host registers for recovery. Runtime-wide, like `durableWorkChanged`.
    /// Defaults to a rejection for a host that keeps no installation id.
    func currentInstallation() async throws -> Data

    /// A value the host keeps encrypted at rest, such as in the Keychain with
    /// a `ThisDeviceOnly` accessibility. Return `nil` when nothing is stored
    /// under `key`, and throw when the store cannot be read or the value no
    /// longer decrypts. The core keeps secrets here that its database must
    /// not hold. Runtime-wide, like `durableWorkChanged`. Defaults to a
    /// rejection for a host with no such store, which turns off the features
    /// that need it.
    func encryptedStorageRead(key: Data) async throws -> Data?

    /// Stores `value` under `key`, encrypted at rest and excluded from
    /// backups, replacing any earlier value. Runtime-wide, like
    /// `durableWorkChanged`. Defaults to a rejection.
    func encryptedStorageWrite(key: Data, value: Data) async throws

    /// Deletes the value stored under `key`. Deleting nothing succeeds.
    /// Runtime-wide, like `durableWorkChanged`. Defaults to a rejection.
    func encryptedStorageDelete(key: Data) async throws

    /// Remove every value `productId` keeps in product storage. Idempotent.
    /// Runtime-wide, like `durableWorkChanged`: the core calls it from
    /// `TrUAPIHostRuntime.clearProductState`, when the product may have no
    /// execution and so no bridge of its own. Every key the product owns for
    /// a wallet or the signed-out state starts with
    /// `truapi:product-storage:v2:<UTF-8 byte length of the id>:<id>:`, so a
    /// shared store removes keys with that prefix and a store kept per
    /// product drops that product's store. The core removes the product's
    /// unscoped `truapi:product-storage:v1:` keys through this bridge's
    /// `storage`, so a host whose runtime-wide `storage` holds no product
    /// values removes those keys here as well.
    /// Defaults to a rejection, so clearing the product's state fails on a
    /// host that has not implemented it.
    func clearProductStorage(productId: ProductId) throws

    /// Scoped key-value storage for the Rust core.
    var storage: HostStorageBackend { get }

    /// Host-wide runtime storage for sessions, pairing and permissions.
    /// Return an existing backend; fetching it must not perform I/O.
    var coreStorage: HostCoreStorageBackend { get }

    /// Invalidates native settings and legacy permission consumers.
    func permissionAuthorizationsChanged(productId: String)

}

/// Native Chat storage and UI surface. Implement and pass to
/// ``WorkerAttempt/openExecution(bridge:storageScope:chat:game:media:)``
/// when the host supports the Chat modality; hosts without it pass nothing.
/// Native Chat storage and UI surface, called from the process-wide dispatch
/// pool shared by every product execution: implementations must be safe to
/// enter concurrently.
///
/// Throw ``HostRejection`` (or an error conforming to `LocalizedError`) to
/// decline a call. A plain `Error` reaches the product as its type name alone,
/// because a value's stored properties would otherwise cross to it.
public protocol ChatHostBridge: AnyObject, Sendable {
    /// Create or resolve a native product Chat room. `roomId` is the id that
    /// the core resolved for the room, and every later call names the room with
    /// it: the id that the core derived, or, for a product built against the
    /// earlier client, the id that the product gave. The core has bounded and
    /// normalized these arguments and screened the icon scheme; escaping them
    /// for the surface that renders them is still the host's job.
    ///
    /// A room id is unique only among the rooms of one product, so the host
    /// keeps each room under the product and the id. A product built against
    /// the earlier client chooses its room ids freely. The host never changes a
    /// room that the product does not host: a room of another product with the
    /// same id, or a room that the product takes part in as a bot.
    ///
    /// The icon is the text form of the room icon: empty for no icon, a
    /// `data:` URL with a Base64 PNG, JPEG or WebP payload, or the CID of a
    /// Bulletin preimage. ``chatRoomIconText(icon:)`` makes it from the
    /// ``ImageSource`` of ``createRoom(roomId:name:icon:config:)``; an archive
    /// icon has no text form, so it is empty here.
    ///
    /// The default ``createRoom(roomId:name:icon:config:)`` calls it for a
    /// room with ``ChatRoomConfig/hostDefault``, so a host that keeps only the
    /// default configuration implements this one. A host that implements
    /// ``createRoom(roomId:name:icon:config:)`` needs nothing here. The default
    /// refuses the room.
    func createRoom(roomId: String, name: String, icon: String) async throws
        -> ChatRoomRegistrationStatus

    /// Create or resolve a room as ``createRoom(roomId:name:icon:)`` does, and
    /// keep `config` for it in the same step, across restarts, for a new room
    /// and for a room that exists. A change of `productSource` discards the
    /// stored messages or the cached pages of the room, and its preview.
    ///
    /// `icon` is an image that the core accepted, or `nil` for no icon. The
    /// icon of a product built against the earlier client is an inline PNG,
    /// JPEG or WebP image or `nil`.
    ///
    /// Throw ``HostChatCreateRoomError/UnsupportedConfig`` for a configuration
    /// the host cannot keep, before it creates or changes anything. The
    /// default keeps only ``ChatRoomConfig/hostDefault``. A host that keeps
    /// other configurations also overrides ``room(roomId:)`` to answer them.
    func createRoom(roomId: String, name: String, icon: ImageSource?, config: ChatRoomConfig) async throws
        -> ChatRoomRegistrationStatus

    /// Register or resolve a native product Chat bot. The core has bounded and
    /// normalized these arguments and screened the icon scheme; escaping them
    /// for the surface that renders them is still the host's job.
    func registerBot(botId: String, name: String, icon: String) async throws
        -> ChatBotRegistrationStatus

    /// Persist a product-authored message in native Chat storage. Throw for a
    /// content variant this host cannot render.
    ///
    /// The core has bounded and screened every field, but a body passes
    /// through byte-for-byte and `ChatFile.sizeBytes` is an unverified product
    /// assertion, so escaping and sizing remain the host's job.
    ///
    /// The returned id is what `ActionTrigger.messageId` carries back, so it
    /// must name this message for as long as the host stores it. An id
    /// arriving in a `reaction` or `reactionRemoved` is product-chosen and
    /// untrusted: it may name a message in another room, or none at all.
    ///
    /// `alt` is the product's one-line description of the message, already
    /// trimmed and screened, for places that list it without drawing it.
    func postMessage(roomId: String, content: ChatMessageContent, alt: String?) async throws -> String

    /// Set what a product's native Chat room shows below its messages, and
    /// keep it until the product sets another. A room without a footer shows
    /// the text input.
    func setRoomFooter(roomId: String, footer: ChatRoomFooter) async throws

    /// Return the current product-scoped native Chat rooms. The default
    /// ``room(roomId:)`` reads the room of each change to a room from this
    /// list, so a host that cannot read its rooms throws: an empty list makes
    /// the core answer `UnknownRoom` for a room that exists.
    func listRooms() async throws -> [ChatRoom]

    /// Return how the product takes part in one room: ``ChatRoomState/unknown``
    /// for a room that the product never created, ``ChatRoomState/bot`` for a
    /// room that it takes part in as a bot, or ``ChatRoomState/hosted(config:)``
    /// with the configuration of the last `createRoom` of a room that it hosts.
    /// The core reads it once before each change to a room. The host looks the
    /// room up among the rooms of the product only, and throws when it cannot
    /// read its rooms. The default finds the room in ``listRooms()`` and pairs
    /// a room that the product hosts with ``ChatRoomConfig/hostDefault``. A
    /// host that serves a Chat Extension v2 request implements `room` with a
    /// read of one room, because the default reads the whole room list for
    /// each change to a room.
    func room(roomId: String) async throws -> ChatRoomState

    /// Replace the name, description, icon and empty-room text of a room, and
    /// answer ``ChatRoomChangeOutcome/applied``. The icon change keeps,
    /// removes or replaces the icon. The default answers
    /// ``ChatRoomChangeOutcome/unsupported``.
    func setRoomMetadata(roomId: String, metadata: ChatRoomMetadata) async throws -> ChatRoomChangeOutcome

    /// Replace how a room shows in the chat list, and answer
    /// ``ChatRoomChangeOutcome/applied``. The default answers
    /// ``ChatRoomChangeOutcome/unsupported``.
    func setRoomPreview(roomId: String, preview: ChatRoomPreview) async throws -> ChatRoomChangeOutcome

    /// Delete a room with its messages, cache and declarations, close its
    /// screen, and answer ``ChatRoomChangeOutcome/applied``. A room that does
    /// not exist is not an error. The core has not checked that the product
    /// created the room, so the host deletes only a room that the product
    /// hosts, and does nothing for any other id. The default answers
    /// ``ChatRoomChangeOutcome/unsupported``.
    func deleteRoom(roomId: String) async throws -> ChatRoomChangeOutcome

    /// Apply one change to the messages of a room. With `persist` the host
    /// stores the change. Without it the host applies the change only to an
    /// open room screen and to the chat list preview.
    ///
    /// Return ``ChatFeedOutcome/applied``, or ``ChatFeedOutcome/refused(error:)``
    /// with the error that names why the host did not apply the change. The
    /// product receives that error as its own. Throw only for a failure of the
    /// host, which the product
    /// receives as `HostFailure`. The default answers
    /// ``ChatFeedOutcome/unsupported``.
    func updateFeed(roomId: String, update: ChatFeedUpdate, persist: Bool) async throws -> ChatFeedOutcome
}

/// Defaults for a host that does not serve the Chat Extension v2 requests yet.
/// The product receives `Unsupported` for each request, with one exception:
/// the host creates a room with the configuration that keeps the behaviour
/// that it serves, and refuses any other before it creates anything. The
/// three-argument `createRoom` refuses the room, so a host implements it or
/// the four-argument one.
public extension ChatHostBridge {
    func createRoom(roomId _: String, name _: String, icon _: String) async throws -> ChatRoomRegistrationStatus {
        throw HostRejection.Rejected(reason: "this host does not create chat rooms")
    }

    func createRoom(
        roomId: String,
        name: String,
        icon: ImageSource?,
        config: ChatRoomConfig
    ) async throws -> ChatRoomRegistrationStatus {
        guard config == .hostDefault else { throw HostChatCreateRoomError.UnsupportedConfig }
        return try await createRoom(roomId: roomId, name: name, icon: chatRoomIconText(icon: icon))
    }

    func room(roomId: String) async throws -> ChatRoomState {
        guard let room = try await listRooms().first(where: { $0.roomId == roomId }) else {
            return .unknown
        }
        switch room.participatingAs {
        case .roomHost:
            return .hosted(config: .hostDefault)
        case .bot:
            return .bot
        }
    }

    func setRoomMetadata(roomId _: String, metadata _: ChatRoomMetadata) async throws -> ChatRoomChangeOutcome {
        .unsupported
    }

    func setRoomPreview(roomId _: String, preview _: ChatRoomPreview) async throws -> ChatRoomChangeOutcome {
        .unsupported
    }

    func deleteRoom(roomId _: String) async throws -> ChatRoomChangeOutcome {
        .unsupported
    }

    func updateFeed(
        roomId _: String,
        update _: ChatFeedUpdate,
        persist _: Bool
    ) async throws -> ChatFeedOutcome {
        .unsupported
    }
}

public extension ChatRoomConfig {
    /// The configuration of a room that declares nothing: the host stores the
    /// messages and serves every part of the room itself.
    static var hostDefault: ChatRoomConfig {
        ChatRoomConfig(productSource: false, reactionDetails: false)
    }
}

/// Native game-reminder surface. Implement and pass to
/// ``TrUAPIHostRuntime/openAppExecution(bridge:productId:chat:game:media:)``
/// when the host can hold reminders; hosts without one pass nothing. Both
/// calls are async, so an implementation may hop to the main actor to answer;
/// implementations must be safe to enter concurrently.
///
/// The host holds one reminder per product: a schedule replaces the reminder
/// the same product already holds. The core asks for no per-product consent.
/// On every schedule the host asks the OS for the permission that delivers
/// the reminder on that device and then for the calendar, adds the game to
/// the calendar whatever the lead time, keeps the reminder across app kill
/// and reboot, and drops it once the game starts.
///
/// Both calls throw ``HostRejection`` (or an error conforming to
/// `LocalizedError`) to decline. A failed schedule reaches the product as a
/// host failure carrying its reason, a failed cancel as its generic error.
public protocol GameHostBridge: AnyObject, Sendable {
    /// Hold `startsAt` (Unix milliseconds, UTC) as this product's reminder,
    /// replacing any it holds, and return what the OS said about each
    /// permission the host consulted. When the OS refuses the calendar or the
    /// permission that delivers the reminder, drop the reminder this product
    /// held and throw.
    func scheduleReminder(startsAt: UInt64) async throws -> HostRemindNextGameResponse

    /// Drop this product's reminder. Dropping none succeeds.
    func cancelReminder() async throws
}

/// Host-implemented contacts surface: a lookup from handles to contacts, and
/// the picker drawn over them.
///
/// Installed once on the runtime with
/// ``TrUAPIHostRuntime/setContacts(_:)``, because the list belongs to the host
/// and not to any one product. A runtime without one answers `contacts.pick`
/// with `Unsupported`.
///
/// No account reaches a product: the picker returns the one person the user
/// chose. Usernames reach the core only through
/// ``contactUsernames(productId:)``, for the game product. Omit the contacts
/// the user has blocked, from both.
public protocol ContactsHostBridge: AnyObject, Sendable {
    /// Resolve one account or nil per requested handle, in order, using current
    /// unblocked contacts. Hash the 32-byte account with BLAKE2b-256 keyed by
    /// `lookup.handleKey`. This runs inline.
    func contacts(lookup: HostContactLookup) throws -> HostContactMatches

    /// Present the picker on behalf of `productId` and report what the user
    /// did. With no contacts, answer `.noContacts` instead of drawing an empty
    /// overlay.
    func pickContact(productId: ProductId) async throws -> HostContactPick

    /// List the dotNS usernames of the unblocked contacts the picker would
    /// offer, each the bare label with no top-level domain. The core asks only
    /// for the game product, so `productId` is not a filter. Called inline,
    /// so answer from what is already in hand. Defaults to `.unsupported`.
    func contactUsernames(productId: ProductId) throws -> HostContactUsernames

    /// Edit the complete selected audience; cancelling does not confirm empty.
    func pickContacts(productId: ProductId, selection: ContactSelection) async throws -> HostContactsPick

    /// Replace host-owned contact labels, independent of shared profile photos.
    func placeContactLabels(productId: ProductId, placed: PlacedContactLabels) async throws
}

public extension ContactsHostBridge {
    func contactUsernames(productId _: ProductId) throws -> HostContactUsernames {
        .unsupported
    }

    func pickContacts(productId: ProductId, selection: ContactSelection) async throws -> HostContactsPick {
        .unsupported
    }

    func placeContactLabels(productId: ProductId, placed: PlacedContactLabels) async throws {
        throw HostContactsPlaceLabelsError.Unsupported
    }
}

/// Host-implemented funding overlay: the native screen a funding session is
/// started from, and the frame a provider's own screens are shown in.
///
/// Installed once on the runtime with ``TrUAPIHostRuntime/setFunding(_:)``,
/// because a session can be opened by any product or by the host's own
/// Balance card, and every one reaches the same overlay. A runtime without one
/// answers Funding calls with `Unsupported`.
///
/// The core owns the sessions. While `presentFunding` is waiting, the session
/// is live: quote it with ``TrUAPIHostRuntime/getFundingQuote(intent:amount:)``
/// and hand it to a provider with
/// ``TrUAPIHostRuntime/selectFundingProvider(intent:providerId:quoteId:)``
/// before answering `.started`.
public protocol FundingHostBridge: AnyObject, Sendable {
    /// Show the overlay for session `intent`, opened by `productId` or by the
    /// host itself when `nil`, on the screen `direction` names, and report
    /// whether the user started or dismissed it. `amount` is a decimal string
    /// of CASH units, `nil` when the opener named none.
    func presentFunding(
        productId: ProductId?,
        intent: String,
        direction: FundingDirection,
        amount: U128?
    ) async throws -> FundingPresentOutcome

    /// Provider `providerId` asks to show a screen for session `intent`. The
    /// core holds it until the host calls
    /// ``TrUAPIHostRuntime/openProviderFrame(intent:)``: at once while the
    /// user looks at the session, otherwise once the user taps a notice that
    /// the provider wants to show something. Called inline.
    func providerFrameRequested(providerId: ProductId, intent: String)

    /// Show `target` for provider `providerId`'s session `intent` in a frame
    /// the host owns, and report how it closed. Called only once the host
    /// opened the request ``providerFrameRequested(providerId:intent:)``
    /// announced. A page is a checked https URL: show its origin, and answer
    /// `.returned` when it reaches its return URL. The core closes the frame
    /// itself, through
    /// ``closeProviderFrame(providerId:intent:)``, once the payment moved.
    func presentProviderFrame(
        providerId: ProductId,
        intent: String,
        target: FundingFrameTarget
    ) async throws -> FundingFrameOutcome

    /// Close the frame
    /// ``presentProviderFrame(providerId:intent:target:)`` shows for
    /// provider `providerId`'s session `intent`, answering that call
    /// `.closed`, and show the session sheet in its place. Does nothing when
    /// no frame is open for it. Called inline.
    func closeProviderFrame(providerId: ProductId, intent: String)

    /// What the core holds about session `intent` changed: `kind` says
    /// which, and the host reads it back from the runtime, as
    /// ``TrUAPIHostRuntime/fundingSession(intent:)``,
    /// ``TrUAPIHostRuntime/fundingOptions(intent:)`` or
    /// ``TrUAPIHostRuntime/fundingQuotes(intent:)``, or
    /// ``TrUAPIHostRuntime/fundingAvailable()`` for `.providers`, whose
    /// `intent` is `nil`. Every session in flight,
    /// and every ended one not yet acknowledged, comes through again when
    /// funding resumes. Called inline, so hand it off rather than drawing
    /// here.
    func fundingChanged(intent: String?, kind: FundingChangeKind)

    /// The country the user is likely in, as an ISO 3166-1 alpha-2 code:
    /// coarse location when already permitted, then the SIM or network
    /// country, then the locale's region. Never asks for a permission.
    func detectedCountry() async -> String?
}

/// Host-implemented top-up engine: claims a source's funds into the user's
/// balance.
///
/// Installed once on the runtime with ``TrUAPIHostRuntime/setTopUp(_:)``.
/// The core has already checked the session and the source keys; a
/// `productAccount` source arrives as its derivation index for the host to
/// derive. The host owns claiming, retries, partial claims, persistence and
/// scoping ids to the product. A runtime without one answers `topUp` and
/// `topUpStatusSubscribe` with `Unsupported`.
public protocol TopUpHostBridge: AnyObject, Sendable {
    /// Start `request` for `productId`, returning once the host has accepted
    /// it. Throw a `HostPaymentTopUpError` to answer with its code; anything
    /// else reaches the product as `Unknown`.
    func topUp(productId: ProductId, request: HostPaymentTopUpRequest) async throws

    /// Follow `productId`'s top-up `id` on the engine, pushing each status
    /// it reports with
    /// ``TrUAPIHostRuntime/notifyTopUpStatus(productId:id:status:)``, and
    /// return when the engine's stream ends. Throw `TopUpNotFound` when the
    /// engine holds no such top-up. The core cancels the call once it has a
    /// final status.
    func followTopUp(productId: ProductId, id: Data) async throws
}

/// Host-implemented payment engine: pays from the user's balance to an
/// account once the user approves.
///
/// Installed once on the runtime with ``TrUAPIHostRuntime/setPayments(_:)``.
/// Answer `InsufficientBalance` whenever the balance is short: the core turns
/// it into `Rejected` for a product without balance access. A runtime without
/// one answers `request` and `statusSubscribe` with `Unsupported`.
public protocol PaymentHostBridge: AnyObject, Sendable {
    /// Ask the user to approve `request` for `productId`, returning once the
    /// user authorized it and the host took it on. Throw a `HostPaymentError`
    /// to answer with its code; anything else reaches the product as
    /// `Unknown`.
    func requestPayment(productId: ProductId, request: HostPaymentRequest) async throws

    /// Follow `productId`'s payment `id` on the engine, pushing each status
    /// it reports with
    /// ``TrUAPIHostRuntime/notifyPaymentStatus(productId:id:status:)``, and
    /// return when the engine's stream ends. Throw `PaymentNotFound` when the
    /// engine holds no such payment. The core cancels the call once it has a
    /// final status.
    func followPayment(productId: ProductId, id: Data) async throws
}

/// Host-implemented balance view: what a payment request can spend right now.
///
/// Installed once on the runtime with ``TrUAPIHostRuntime/setBalance(_:)``.
/// The core checks the product's balance access itself, so never prompt for
/// it here. A runtime without one answers `balanceSubscribe` with
/// `Unsupported`.
public protocol BalanceHostBridge: AnyObject, Sendable {
    /// Follow the user's spendable balance, pushing the current one and each
    /// change with ``TrUAPIHostRuntime/notifyBalance(available:)``, and
    /// return when the stream ends. The core cancels the call once no product
    /// follows the balance, and calls again when one does.
    func followBalance() async throws
}

/// Draws the viewfinder for `scanner.scan`, following the rules on the core's
/// `ScannerPlatform`. Closes it when the task is cancelled.
public protocol ScannerHostBridge: AnyObject, Sendable {
    func scanCode(
        productId: ProductId,
        executionKind: ExecutableKind,
        request: HostScannerScanRequest
    ) async throws -> HostScan
}

public extension HostBridge {
    /// Override on the process bridge if it caches canonical permission decisions.
    func permissionAuthorizationsChanged(productId: String) {}

    /// Default no-op logger. Override to plumb into your logging framework.
    func onCoreLog(marker: String, detail: String) {}
    func onCoreEvent(marker: String, attributes: [CoreAttribute]) {}
    func pushNotification(request: HostPushNotificationRequest) async throws -> UInt32 { 0 }
    func cancelNotification(id: UInt32) throws {}
    func receiverAuthority(productId: String) async throws -> ReceivingAuthority? { nil }
    func receiverConsent(authority: ReceivingAuthority, watches: [ReceivingWatch]) async throws -> Bool {
        throw HostRejection.Rejected(reason: "background receiving unsupported")
    }
    func receiverChanged() async throws {
        throw HostRejection.Rejected(reason: "background receiving unsupported")
    }
    func receiverCommand(productId: String, action: UInt8, payload: Data) async throws -> Data? { nil }
    func activationEvents() async throws -> [NotificationActivation] {
        throw HostRejection.Rejected(reason: "notification activation unsupported")
    }
    func acknowledgeActivation(sequence: UInt64) async throws {
        throw HostRejection.Rejected(reason: "notification activation unsupported")
    }
    func authStateChanged(state: AuthState) {}
    func chainConnect(genesisHash: Data) throws -> UInt32? { nil }
    func allowedHopEndpoints(bulletinGenesisHash: Data) async throws -> [String] { [] }
    func hopConnect(bulletinGenesisHash: Data, endpoint: String) throws -> UInt32? { nil }
    func chainSend(connectionId: UInt32, request: String) throws {}
    func chainClose(connectionId: UInt32) throws {}
    func confirmUserAction(review: UserConfirmationReview) async throws -> Bool { false }
    func confirmPermission(review: UserConfirmationReview) async throws -> PermissionDecision {
        try await confirmUserAction(review: review) ? .allowAlways : .deny
    }
    func lookupPreimage(key: Data) async throws -> Data? { nil }
    func identityUsernameCandidates(username: String, peopleChainGenesisHash: Data) async throws -> [Data] {
        throw HostRejection.Rejected(reason: "native identity backend unavailable")
    }
    func currentTheme() throws -> HostThemeSubscribeItem {
        HostThemeSubscribeItem(name: .default, variant: .dark)
    }
    func currentLocale() throws -> HostLocaleSubscribeItem {
        HostLocaleSubscribeItem(
            languageTag: Locale.current.identifier(.bcp47),
            timeZone: TimeZone.current.identifier
        )
    }
    func localizeTimestamps(request: HostLocaleLocalizeTimestampsRequest) async throws
        -> HostLocaleLocalizeTimestampsResponse {
        guard !request.languageTag.isEmpty,
              let zone = TimeZone(identifier: request.timeZone),
              request.timestampsMs.count <= 128,
              request.timestampsMs.allSatisfy({ $0 <= 253_402_300_799_999 }) else {
            throw HostRejection.Rejected(reason: "Invalid timestamp localization request")
        }
        let locale = Locale(identifier: request.languageTag)
        let key = DateFormatter()
        key.locale = Locale(identifier: "en_US_POSIX")
        key.calendar = Calendar(identifier: .gregorian)
        key.timeZone = zone
        key.dateFormat = "yyyy-MM-dd"
        let time = DateFormatter()
        time.locale = locale
        time.timeZone = zone
        time.timeStyle = .short
        let date = DateFormatter()
        date.locale = locale
        date.timeZone = zone
        date.dateStyle = .long
        let detail = DateFormatter()
        detail.locale = locale
        detail.timeZone = zone
        detail.dateStyle = .full
        detail.timeStyle = .long
        return try HostLocaleLocalizeTimestampsResponse(timestamps: request.timestampsMs.map {
            let instant = Date(timeIntervalSince1970: Double($0) / 1_000)
            let localDate = key.string(from: instant)
            guard localDate.count == 10 else {
                throw HostRejection.Rejected(reason: "Local date is outside the four-digit year range")
            }
            return HostLocaleLocalizedTimestamp(
                localDate: localDate,
                time: time.string(from: instant),
                date: date.string(from: instant),
                dateTime: detail.string(from: instant)
            )
        })
    }
    func transactionExtensionVersions() async throws -> ExtensionVersionMap {
        ExtensionVersionMap(chains: [])
    }
    func workerCrashing(productId: ProductId, crashes: UInt32) {}
    func devicePaired(device: PairedSsoPeer) {}
    func durableWorkChanged(pending: Bool) {}
    func clearProductStorage(productId _: ProductId) throws {
        throw HostLocalStorageReadError.Unknown(reason: "this host does not clear product storage")
    }
    func currentInstallation() async throws -> Data {
        throw HostRejection.Rejected(reason: "this host keeps no installation id")
    }
    func encryptedStorageRead(key: Data) async throws -> Data? {
        throw HostRejection.Rejected(reason: "this host keeps no encrypted storage")
    }
    func encryptedStorageWrite(key: Data, value: Data) async throws {
        throw HostRejection.Rejected(reason: "this host keeps no encrypted storage")
    }

    func encryptedStorageDelete(key: Data) async throws {
        throw HostRejection.Rejected(reason: "this host keeps no encrypted storage")
    }
    func devicePermissionStatus(request: HostDevicePermissionRequest) async throws
        -> DevicePermissionStatus { .notApplicable }
    func setExpandedCardCovered(covered: Bool) async throws -> ExpandedCardCoverOutcome {
        .unsupported
    }
    func turnExpandedCard(side: PocketCardSide) async throws -> ExpandedCardTurnOutcome {
        .unsupported
    }

}

/// Kept separate from product callbacks so executions cannot replace custody.
private final class NativeCoinageCallbackAdapter: NativeCoinageCallbacks, @unchecked Sendable {
    private let bridge: NativeCoinageHost

    init(bridge: NativeCoinageHost) {
        self.bridge = bridge
    }

    func nativeCoinage(request: NativeCoinageRequest) async throws -> NativeCoinageCallbackResult {
        do {
            return NativeCoinageCallbackResult(response: try await bridge.nativeCoinage(request: request))
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            // Even typed HostRejection values may embed secret-bearing native errors.
            throw HostRejection.Rejected(reason: "Native Coinage wallet operation failed")
        }
    }
}

/// Adapter that bridges the public `ChatHostBridge` to the generated UniFFI
/// `NativeChatCallbacks` protocol.
private final class ChatCallbackAdapter: NativeChatCallbacks, @unchecked Sendable {
    private let bridge: ChatHostBridge

    init(bridge: ChatHostBridge) {
        self.bridge = bridge
    }

    func createRoom(
        roomId: String,
        name: String,
        icon: ImageSource?,
        config: ChatRoomConfig
    ) async throws -> ChatRoomRegistrationStatus {
        try await withRoomRejection {
            try await bridge.createRoom(roomId: roomId, name: name, icon: icon, config: config)
        }
    }

    func registerBot(
        botId: String,
        name: String,
        icon: String
    ) async throws -> ChatBotRegistrationStatus {
        try await withHostRejection {
            try await bridge.registerBot(botId: botId, name: name, icon: icon)
        }
    }

    func postMessage(roomId: String, content: ChatMessageContent, alt: String?) async throws -> String {
        try await withHostRejection {
            try await bridge.postMessage(roomId: roomId, content: content, alt: alt)
        }
    }

    func setRoomFooter(roomId: String, footer: ChatRoomFooter) async throws {
        try await withHostRejection {
            try await bridge.setRoomFooter(roomId: roomId, footer: footer)
        }
    }

    func listRooms() async throws -> [ChatRoom] {
        try await withHostRejection { try await bridge.listRooms() }
    }

    func room(roomId: String) async throws -> ChatRoomState {
        try await withHostRejection { try await bridge.room(roomId: roomId) }
    }

    func setRoomMetadata(roomId: String, metadata: ChatRoomMetadata) async throws -> ChatRoomChangeOutcome {
        try await withHostRejection {
            try await bridge.setRoomMetadata(roomId: roomId, metadata: metadata)
        }
    }

    func setRoomPreview(roomId: String, preview: ChatRoomPreview) async throws -> ChatRoomChangeOutcome {
        try await withHostRejection {
            try await bridge.setRoomPreview(roomId: roomId, preview: preview)
        }
    }

    func deleteRoom(roomId: String) async throws -> ChatRoomChangeOutcome {
        try await withHostRejection { try await bridge.deleteRoom(roomId: roomId) }
    }

    func updateFeed(roomId: String, update: ChatFeedUpdate, persist: Bool) async throws -> ChatFeedOutcome {
        try await withHostRejection {
            try await bridge.updateFeed(roomId: roomId, update: update, persist: persist)
        }
    }

    /// Pass a ``HostChatCreateRoomError`` to the product as it is, and any
    /// other error as ``HostChatCreateRoomError/Unknown(reason:)``. A
    /// ``HostRejection`` keeps the reason that the host wrote.
    private func withRoomRejection<T>(_ operation: () async throws -> T) async throws -> T {
        do {
            return try await operation()
        } catch let refusal as HostChatCreateRoomError {
            throw refusal
        } catch HostRejection.Rejected(let reason) {
            throw HostChatCreateRoomError.Unknown(reason: reason)
        } catch {
            throw HostChatCreateRoomError.Unknown(reason: error.hostRejectionReason)
        }
    }
}

/// Adapter that bridges the public `GameHostBridge` to the generated UniFFI
/// `NativeGameCallbacks` protocol.
private final class GameCallbackAdapter: NativeGameCallbacks, @unchecked Sendable {
    private let bridge: GameHostBridge

    init(bridge: GameHostBridge) {
        self.bridge = bridge
    }

    func scheduleReminder(startsAt: UInt64) async throws -> HostRemindNextGameResponse {
        try await withHostRejection { try await bridge.scheduleReminder(startsAt: startsAt) }
    }

    func cancelReminder() async throws {
        try await withHostRejection { try await bridge.cancelReminder() }
    }
}

/// Adapter that bridges the public `ContactsHostBridge` to the generated
/// UniFFI `NativeContactsCallbacks` protocol.
private final class ContactsCallbackAdapter: NativeContactsCallbacks, @unchecked Sendable {
    private let bridge: ContactsHostBridge

    init(bridge: ContactsHostBridge) {
        self.bridge = bridge
    }

    func contacts(lookup: HostContactLookup) throws -> HostContactMatches {
        try withHostRejection { try bridge.contacts(lookup: lookup) }
    }

    func pickContact(productId: ProductId) async throws -> HostContactPick {
        try await withHostRejection { try await bridge.pickContact(productId: productId) }
    }

    func contactUsernames(productId: ProductId) throws -> HostContactUsernames {
        try withHostRejection { try bridge.contactUsernames(productId: productId) }
    }

    func pickContacts(productId: ProductId, selection: ContactSelection) async throws -> HostContactsPick {
        do {
            return try await bridge.pickContacts(productId: productId, selection: selection)
        } catch let error as HostRejection {
            throw error
        } catch {
            throw HostRejection.Rejected(reason: hostRejectionReason(error))
        }
    }

    func placeContactLabels(productId: ProductId, placed: PlacedContactLabels) async throws {
        do {
            try await bridge.placeContactLabels(productId: productId, placed: placed)
        } catch let error as HostContactsPlaceLabelsError {
            throw error
        } catch {
            throw HostContactsPlaceLabelsError.Unknown(reason: "contact label callback failed")
        }
    }
}

/// Adapter that bridges the public `ScannerHostBridge` to the generated UniFFI
/// `NativeScannerCallbacks` protocol.
private final class ScannerCallbackAdapter: NativeScannerCallbacks, @unchecked Sendable {
    private let bridge: ScannerHostBridge

    init(bridge: ScannerHostBridge) {
        self.bridge = bridge
    }

    func scanCode(
        productId: ProductId,
        executionKind: ExecutableKind,
        request: HostScannerScanRequest
    ) async throws -> HostScan {
        try await withHostRejection {
            try await bridge.scanCode(productId: productId, executionKind: executionKind, request: request)
        }
    }
}

/// Adapter that bridges the public `FundingHostBridge` to the generated
/// UniFFI `NativeFundingCallbacks` protocol.
private final class FundingCallbackAdapter: NativeFundingCallbacks, @unchecked Sendable {
    private let bridge: FundingHostBridge

    init(bridge: FundingHostBridge) {
        self.bridge = bridge
    }

    func presentFunding(
        productId: ProductId?,
        intent: String,
        direction: FundingDirection,
        amount: U128?
    ) async throws -> FundingPresentOutcome {
        try await withHostRejection {
            try await bridge.presentFunding(
                productId: productId,
                intent: intent,
                direction: direction,
                amount: amount
            )
        }
    }

    func providerFrameRequested(providerId: ProductId, intent: String) {
        bridge.providerFrameRequested(providerId: providerId, intent: intent)
    }

    func presentProviderFrame(
        providerId: ProductId,
        intent: String,
        target: FundingFrameTarget
    ) async throws -> FundingFrameOutcome {
        try await withHostRejection {
            try await bridge.presentProviderFrame(
                providerId: providerId,
                intent: intent,
                target: target
            )
        }
    }

    func closeProviderFrame(providerId: ProductId, intent: String) {
        bridge.closeProviderFrame(providerId: providerId, intent: intent)
    }

    func fundingChanged(intent: String?, kind: FundingChangeKind) {
        bridge.fundingChanged(intent: intent, kind: kind)
    }

    func detectedCountry() async -> String? {
        await bridge.detectedCountry()
    }
}

/// Adapter that bridges the public `TopUpHostBridge` to the generated UniFFI
/// `NativeTopUpCallbacks` protocol.
private final class TopUpCallbackAdapter: NativeTopUpCallbacks, @unchecked Sendable {
    private let bridge: TopUpHostBridge

    init(bridge: TopUpHostBridge) {
        self.bridge = bridge
    }

    func topUp(productId: ProductId, request: HostPaymentTopUpRequest) async throws {
        do {
            try await bridge.topUp(productId: productId, request: request)
        } catch let error as HostPaymentTopUpError {
            throw error
        } catch {
            throw HostPaymentTopUpError.Unknown(reason: error.hostRejectionReason)
        }
    }

    func followTopUp(productId: ProductId, id: Bytes32) async throws {
        do {
            try await bridge.followTopUp(productId: productId, id: id)
        } catch let error as HostPaymentTopUpStatusSubscribeError {
            throw error
        } catch {
            throw HostPaymentTopUpStatusSubscribeError.Unknown(reason: error.hostRejectionReason)
        }
    }
}

/// Adapter that bridges the public `PaymentHostBridge` to the generated UniFFI
/// `NativePaymentCallbacks` protocol.
private final class PaymentCallbackAdapter: NativePaymentCallbacks, @unchecked Sendable {
    private let bridge: PaymentHostBridge

    init(bridge: PaymentHostBridge) {
        self.bridge = bridge
    }

    func requestPayment(productId: ProductId, request: HostPaymentRequest) async throws {
        do {
            try await bridge.requestPayment(productId: productId, request: request)
        } catch let error as HostPaymentError {
            throw error
        } catch {
            throw HostPaymentError.Unknown(reason: error.hostRejectionReason)
        }
    }

    func followPayment(productId: ProductId, id: Bytes32) async throws {
        do {
            try await bridge.followPayment(productId: productId, id: id)
        } catch let error as HostPaymentStatusSubscribeError {
            throw error
        } catch {
            throw HostPaymentStatusSubscribeError.Unknown(reason: error.hostRejectionReason)
        }
    }
}

/// Adapter that bridges the public `BalanceHostBridge` to the generated UniFFI
/// `NativeBalanceCallbacks` protocol.
private final class BalanceCallbackAdapter: NativeBalanceCallbacks, @unchecked Sendable {
    private let bridge: BalanceHostBridge

    init(bridge: BalanceHostBridge) {
        self.bridge = bridge
    }

    func followBalance() async throws {
        do {
            try await bridge.followBalance()
        } catch let error as HostRejection {
            throw error
        } catch {
            throw HostRejection.Rejected(reason: error.hostRejectionReason)
        }
    }
}

/// Adapter that bridges the public `HostBridge` to the generated UniFFI
/// `HostCallbacks` protocol. Kept private so the generated names never
/// leak into consumers.
private final class HostCallbackAdapter: HostCallbacks, @unchecked Sendable {
    private let bridge: HostBridge
    private let coreStorage: HostCoreStorageBackend
    private let coreGroup: UUID

    init(bridge: HostBridge, coreGroup: UUID) {
        self.bridge = bridge
        self.coreStorage = bridge.coreStorage
        self.coreGroup = coreGroup
    }

    func onCoreLog(marker: String, detail: String) {
        bridge.onCoreLog(marker: marker, detail: detail)
    }

    func onCoreEvent(marker: String, attributes: [CoreAttribute]) {
        bridge.onCoreEvent(marker: marker, attributes: attributes)
    }

    func workerCrashing(productId: ProductId, crashes: UInt32) {
        bridge.workerCrashing(productId: productId, crashes: crashes)
    }

    func devicePaired(device: PairedSsoPeer) {
        bridge.devicePaired(device: device)
    }

    func durableWorkChanged(pending: Bool) {
        bridge.durableWorkChanged(pending: pending)
    }

    func currentInstallation() async throws -> Data {
        try await withHostRejection {
            try await bridge.currentInstallation()
        }
    }

    func encryptedStorageRead(key: Data) async throws -> Data? {
        try await withHostRejection {
            try await bridge.encryptedStorageRead(key: key)
        }
    }

    func encryptedStorageWrite(key: Data, value: Data) async throws {
        try await withHostRejection {
            try await bridge.encryptedStorageWrite(key: key, value: value)
        }
    }

    func encryptedStorageDelete(key: Data) async throws {
        try await withHostRejection {
            try await bridge.encryptedStorageDelete(key: key)
        }
    }

    func navigateTo(url: String) async throws {
        try await withNavigationRejection {
            try await bridge.navigateTo(url: url)
        }
    }

    func pushNotification(request: HostPushNotificationRequest) async throws -> UInt32 {
        try await withHostRejection {
            try await bridge.pushNotification(request: request)
        }
    }

    func cancelNotification(id: UInt32) throws {
        try withHostRejection {
            try bridge.cancelNotification(id: id)
        }
    }

    func receiverAuthority(productId: String) async throws -> ReceivingAuthority? {
        try await withHostRejection { try await bridge.receiverAuthority(productId: productId) }
    }

    func receiverConsent(authority: ReceivingAuthority, watches: [ReceivingWatch]) async throws -> Bool {
        try await withHostRejection { try await bridge.receiverConsent(authority: authority, watches: watches) }
    }

    func receiverChanged() async throws {
        try await withHostRejection { try await bridge.receiverChanged() }
    }

    func receiverCommand(productId: String, action: UInt8, payload: Data) async throws -> Data? {
        try await withHostRejection {
            try await bridge.receiverCommand(productId: productId, action: action, payload: payload)
        }
    }

    func activationEvents() async throws -> [NotificationActivation] {
        try await withHostRejection { try await bridge.activationEvents() }
    }

    func acknowledgeActivation(sequence: UInt64) async throws {
        try await withHostRejection { try await bridge.acknowledgeActivation(sequence: sequence) }
    }

    func devicePermission(
        product: ProductExecutionConfig,
        request: HostDevicePermissionRequest
    ) async throws -> PermissionDecision {
        try await withHostRejection {
            try await bridge.devicePermission(
                product: product,
                request: request
            )
        }
    }

    func devicePermissionStatus(request: HostDevicePermissionRequest) async throws
        -> DevicePermissionStatus
    {
        try await withHostRejection {
            try await bridge.devicePermissionStatus(request: request)
        }
    }

    func setExpandedCardCovered(covered: Bool) async throws -> ExpandedCardCoverOutcome {
        try await withHostRejection {
            try await bridge.setExpandedCardCovered(covered: covered)
        }
    }

    func turnExpandedCard(side: PocketCardSide) async throws -> ExpandedCardTurnOutcome {
        try await withHostRejection {
            try await bridge.turnExpandedCard(side: side)
        }
    }

    func remotePermission(
        product: ProductExecutionConfig,
        request: RemotePermission
    ) async throws -> PermissionDecision {
        try await withHostRejection {
            try await bridge.remotePermission(
                product: product,
                request: request
            )
        }
    }

    func authStateChanged(state: AuthState) {
        bridge.authStateChanged(state: state)
    }

    func coreStorageKeys() async throws -> [Data] {
        try withHostRejection { try bridge.coreStorage.keys() }
    }

    func permissionAuthorizationsChanged(productId: String) {
        bridge.permissionAuthorizationsChanged(productId: productId)
    }

    func coreStorageRead(key: Data) throws -> Data? {
        try withHostRejection {
            try CoreStorageCoordinator.shared.transaction(store: coreStorage.storageIdentifier, key: key) {
                try coreStorage.read(key: key)
            }
        }
    }

    func coreStorageWrite(key: Data, value: Data) throws {
        try withHostRejection {
            try CoreStorageCoordinator.shared.transaction(store: coreStorage.storageIdentifier, key: key) {
                try coreStorage.write(key: key, value: value)
            }
        }
    }

    func coreStorageClear(key: Data) throws {
        try withHostRejection {
            try CoreStorageCoordinator.shared.transaction(store: coreStorage.storageIdentifier, key: key) {
                try coreStorage.clear(key: key)
            }
        }
    }

    func compareExchangeCoreStorage(
        key: Data, expected: Data?, replacement: Data, notifyOnSuccess: Bool
    ) async throws -> Bool {
        try await withHostRejection {
            try CoreStorageCoordinator.shared.transaction(store: coreStorage.storageIdentifier, key: key) {
                guard try coreStorage.read(key: key) == expected else { return false }
                try coreStorage.write(key: key, value: replacement)
                if notifyOnSuccess { coreStorageChanged(key: key) }
                return true
            }
        }
    }

    func coreStorageChanged(key: Data) {
        CoreStorageCoordinator.shared.changed(key: key, store: coreStorage.storageIdentifier,
            origin: coreGroup, bridge: bridge)
    }

    func chainConnect(genesisHash: Data) throws -> UInt32? {
        try withHostRejection {
            try bridge.chainConnect(genesisHash: genesisHash)
        }
    }

    func allowedHopEndpoints(bulletinGenesisHash: Data) async throws -> [String] {
        try await withHostRejection {
            try await bridge.allowedHopEndpoints(bulletinGenesisHash: bulletinGenesisHash)
        }
    }

    func hopConnect(bulletinGenesisHash: Data, endpoint: String) throws -> UInt32? {
        try withHostRejection {
            try bridge.hopConnect(bulletinGenesisHash: bulletinGenesisHash, endpoint: endpoint)
        }
    }

    func chainSend(connectionId: UInt32, request: String) throws {
        try withHostRejection {
            try bridge.chainSend(connectionId: connectionId, request: request)
        }
    }

    func chainClose(connectionId: UInt32) throws {
        try withHostRejection {
            try bridge.chainClose(connectionId: connectionId)
        }
    }

    func pickChatFiles(request: NativeChatFilePickRequest) async throws -> [NativeChatPickedFile] {
        try await withChatFileRejection { try await bridge.pickChatFiles(request: request) }
    }

    func readChatFile(sourceId: String, offset: UInt64, length: UInt32) async throws -> Data {
        try await withChatFileRejection {
            try await bridge.readChatFile(sourceId: sourceId, offset: offset, length: length)
        }
    }

    func releaseChatFile(sourceId: String) async throws {
        try await withChatFileRejection { try await bridge.releaseChatFile(sourceId: sourceId) }
    }

    func beginChatFileExport(request: NativeChatFileExportRequest) async throws -> String? {
        try await withChatFileRejection { try await bridge.beginChatFileExport(request: request) }
    }

    func writeChatFileExport(exportId: String, offset: UInt64, data: Data) async throws {
        try await withChatFileRejection {
            try await bridge.writeChatFileExport(exportId: exportId, offset: offset, data: data)
        }
    }

    func finishChatFileExport(exportId: String) async throws {
        try await withChatFileRejection { try await bridge.finishChatFileExport(exportId: exportId) }
    }

    func cancelChatFileExport(exportId: String) async throws {
        try await withChatFileRejection { try await bridge.cancelChatFileExport(exportId: exportId) }
    }

    private func withChatFileRejection<T>(_ operation: () async throws -> T) async throws -> T {
        do {
            return try await operation()
        } catch is CancellationError {
            throw CancellationError()
        } catch {
            // Foundation/provider errors can contain a selected path or handle.
            throw HostRejection.Rejected(reason: "native Chat file operation unavailable or failed")
        }
    }

    func confirmUserAction(review: UserConfirmationReview) async throws -> Bool {
        try await withHostRejection {
            try await bridge.confirmUserAction(review: review)
        }
    }

    func confirmPermission(review: UserConfirmationReview) async throws -> PermissionDecision {
        try await withHostRejection {
            try await bridge.confirmPermission(review: review)
        }
    }

    func lookupPreimage(key: Data) async throws -> Data? {
        try await withHostRejection {
            try await bridge.lookupPreimage(key: key)
        }
    }

    func identityUsernameCandidates(username: String, peopleChainGenesisHash: Data) async throws -> [Data] {
        try await withHostRejection {
            try await bridge.identityUsernameCandidates(
                username: username, peopleChainGenesisHash: peopleChainGenesisHash
            )
        }
    }

    func currentTheme() throws -> HostThemeSubscribeItem {
        try withHostRejection {
            try bridge.currentTheme()
        }
    }

    func currentLocale() throws -> HostLocaleSubscribeItem {
        try withHostRejection {
            try bridge.currentLocale()
        }
    }

    func localizeTimestamps(request: HostLocaleLocalizeTimestampsRequest) async throws
        -> HostLocaleLocalizeTimestampsResponse {
        try await withHostRejection {
            try await bridge.localizeTimestamps(request: request)
        }
    }

    func featureSupported(request: HostFeatureSupportedRequest) async throws -> Bool {
        try await withHostRejection {
            try await bridge.featureSupported(request: request)
        }
    }

    func transactionExtensionVersions() async throws -> ExtensionVersionMap {
        try await withHostRejection {
            try await bridge.transactionExtensionVersions()
        }
    }

    func localStorageRead(key: String) throws -> Data? {
        try withStorageError {
            try bridge.storage.read(key: key)
        }
    }

    func localStorageWrite(key: String, value: Data) throws {
        try withStorageError {
            try bridge.storage.write(key: key, value: value)
        }
    }

    func localStorageClear(key: String) throws {
        try withStorageError {
            try bridge.storage.clear(key: key)
        }
    }

    func localStorageKeys(prefix: String) throws -> [String] {
        try withStorageError {
            try bridge.storage.keys(prefix: prefix)
        }
    }

    func clearProductStorage(productId: ProductId) throws {
        try withStorageError {
            try bridge.clearProductStorage(productId: productId)
        }
    }

    private func withNavigationRejection<T>(_ operation: () throws -> T) throws -> T {
        do {
            return try operation()
        } catch let error as HostNavigateToError {
            throw error
        } catch {
            throw HostNavigateToError.Unknown(reason: error.hostRejectionReason)
        }
    }

    private func withNavigationRejection<T>(_ operation: () async throws -> T) async throws -> T {
        do {
            return try await operation()
        } catch let error as HostNavigateToError {
            throw error
        } catch {
            throw HostNavigateToError.Unknown(reason: error.hostRejectionReason)
        }
    }

    private func withStorageError<T>(_ operation: () throws -> T) throws -> T {
        do {
            return try operation()
        } catch let error as HostLocalStorageReadError {
            throw error
        } catch {
            throw HostLocalStorageReadError.Unknown(reason: error.hostRejectionReason)
        }
    }
}

/// Identifies one host runtime for cross-runtime storage refresh. Pass the
/// same value to the runtime and the worker opens performed by its engine.
public struct TrUAPICoreStorageScope: Sendable {
    fileprivate let id = UUID()

    public init() {}
}

/// Process-owned Rust host runtime. Product executables open independent
/// connections from this object and share its authentication and core services.
/// It shares the host's in-memory Remote Config store and opens its database at runtime startup.
public final class TrUAPIHostRuntime: @unchecked Sendable {
    private let inner: NativeTrUApiHostRuntime
    private let callbackRetainer: HostCallbacks
    private let nativeWalletRetainer: NativeCoinageCallbacks?
    private let notificationCenter: NotificationCenter
    private let foregroundObserver: NSObjectProtocol
    private var contactsRetainer: NativeContactsCallbacks?
    private var fundingRetainer: NativeFundingCallbacks?
    private var topUpRetainer: NativeTopUpCallbacks?
    private var paymentsRetainer: NativePaymentCallbacks?
    private var balanceRetainer: NativeBalanceCallbacks?
    private var scannerRetainer: NativeScannerCallbacks?
    private let coreGroup: UUID

    /// Register native custody once; nil selects the built-in Rust wallet.
    /// If the engine runs workers, pass its scope here as well as at startup.
    public convenience init(
        bridge: HostBridge,
        runtimeConfig: HostRuntimeConfig,
        remoteConfig: CoreRemoteConfigStore,
        nativeWallet: NativeCoinageHost? = nil,
        workerEngine: WorkerEngine,
        storageScope: TrUAPICoreStorageScope = TrUAPICoreStorageScope()
    ) throws {
        try self.init(
            bridge: bridge,
            runtimeConfig: runtimeConfig,
            remoteConfig: remoteConfig,
            nativeWallet: nativeWallet,
            notificationCenter: .default,
            workerEngine: workerEngine,
            storageScope: storageScope
        )
    }

    init(
        bridge: HostBridge,
        runtimeConfig: HostRuntimeConfig,
        remoteConfig: CoreRemoteConfigStore,
        nativeWallet: NativeCoinageHost? = nil,
        notificationCenter: NotificationCenter,
        workerEngine: WorkerEngine,
        storageScope: TrUAPICoreStorageScope = TrUAPICoreStorageScope()
    ) throws {
        coreGroup = storageScope.id
        let adapter = HostCallbackAdapter(bridge: bridge, coreGroup: storageScope.id)
        callbackRetainer = adapter
        let walletAdapter = nativeWallet.map { NativeCoinageCallbackAdapter(bridge: $0) }
        nativeWalletRetainer = walletAdapter
        let inner = try NativeTrUApiHostRuntime.withRuntimeConfig(
            callbacks: adapter,
            runtimeConfig: runtimeConfig,
            remoteConfig: remoteConfig,
            nativeWallet: walletAdapter,
            workerEngine: workerEngine
        )
        self.inner = inner
        self.notificationCenter = notificationCenter
        // iOS reclaims a suspended app's listening sockets. Rebinding waits on
        // the Rust runtime's threads, so it runs off the main thread and at their QoS.
        foregroundObserver = notificationCenter.addObserver(
            forName: UIApplication.willEnterForegroundNotification,
            object: nil,
            queue: nil
        ) { _ in
            inner.refreshStack()
            DispatchQueue.global().async(flags: .noQoS) {
                inner.relistenWsBridge()
            }
        }
    }

    deinit {
        notificationCenter.removeObserver(foregroundObserver)
    }

    /// Install the host's contacts adapter, which owns the contact list and
    /// draws the picker.
    ///
    /// Set-once, so the picker cannot change hands under a running product.
    /// Answers whether this call installed it. Call it before opening any
    /// product execution.
    @discardableResult
    public func setContacts(_ contacts: ContactsHostBridge) -> Bool {
        let adapter = ContactsCallbackAdapter(bridge: contacts)
        contactsRetainer = adapter
        return inner.setContactsCallbacks(callbacks: adapter)
    }

    /// Invalidate previously resolved handles and placements when a contact changes.
    public func notifyContactsChanged() {
        inner.notifyContactsChanged()
    }

    /// Install the host's scanner before opening any product execution.
    /// Set-once: answers whether this call installed it.
    @discardableResult
    public func setScanner(_ scanner: ScannerHostBridge) -> Bool {
        let adapter = ScannerCallbackAdapter(bridge: scanner)
        scannerRetainer = adapter
        return inner.setScannerCallbacks(callbacks: adapter)
    }

    /// Follow the stack's published descriptor, fetched on the core's schedule
    /// and when the app returns to the foreground.
    ///
    /// Only the first call installs; returns whether this one did. The runtime
    /// keeps `stack` alive, so `stack` must hold the runtime weakly.
    @discardableResult
    public func setStack(_ stack: StackHostBridge) -> Bool {
        inner.setStackCallbacks(callbacks: StackCallbackAdapter(bridge: stack))
    }

    /// The current status of the stack the runtime runs.
    public func stackStatus() -> StackStatus {
        inner.stackStatus()
    }

    /// Fetch the descriptor now without waiting. Does nothing before
    /// ``setStack(_:)``.
    public func refreshStack() {
        inner.refreshStack()
    }

    /// Install the host's funding overlay, which every funding session is
    /// started from, whoever opened it.
    ///
    /// Set-once. Answers whether this call installed it. Call it before
    /// opening any product execution.
    @discardableResult
    public func setFunding(_ funding: FundingHostBridge) -> Bool {
        let adapter = FundingCallbackAdapter(bridge: funding)
        guard inner.setFundingCallbacks(callbacks: adapter) else { return false }
        fundingRetainer = adapter
        return true
    }

    /// Open a funding session on the host's own behalf, as the Balance card
    /// does, and show the overlay. `amount` is a decimal string of CASH units.
    /// Answers the session id, or `nil` when the user dismissed it.
    public func openFunding(direction: FundingDirection, amount: U128? = nil) async throws -> String? {
        try await inner.openFunding(direction: direction, amount: amount)
    }

    /// Cancel session `intent` at the user's request. Before money moved the
    /// provider is asked to stop, and asking again ends the session; after,
    /// the provider answers with an offer the user confirms, or a refusal.
    @discardableResult
    public func cancelFunding(intent: String) async throws -> CancelOutcome {
        try await inner.cancelFunding(intent: intent)
    }

    /// Answer the provider's cancel offer on session `intent`: the terms the
    /// user accepted, as they were shown, or `nil` to decline. Terms other
    /// than the offer's accept nothing and answer `.noOffer`.
    @discardableResult
    public func confirmFundingCancel(intent: String, terms: CancelTerms?) async throws -> CancelConfirmation {
        try await inner.confirmFundingCancel(intent: intent, terms: terms)
    }

    /// Every ended funding session, as summaries newest first. Read it
    /// whenever history is shown.
    public func fundingHistory() -> [FundingSessionSummary] {
        inner.fundingHistory()
    }

    /// Ended session `intent`'s summary, as ``fundingHistory()`` lists it.
    public func fundingSummary(intent: String) -> FundingSessionSummary? {
        inner.fundingSummary(intent: intent)
    }

    /// Whether session `intent` is still open, so its overlay can be shown
    /// again.
    public func fundingSessionOpen(intent: String) -> Bool {
        inner.fundingSessionOpen(intent: intent)
    }

    /// Record that the host told the user how ended session `intent` went.
    /// Until then the core hands it over again on each resume.
    @discardableResult
    public func acknowledgeFundingSession(intent: String) async throws -> Bool {
        try await inner.acknowledgeFundingSession(intent: intent)
    }

    /// Session `intent` as the core holds it, `nil` once only its summary
    /// is kept. Read it on ``FundingHostBridge/fundingChanged(intent:kind:)``.
    public func fundingSession(intent: String) -> FundingSession? {
        inner.fundingSession(intent: intent)
    }

    /// Show the screen session `intent`'s provider asked for through
    /// ``FundingHostBridge/providerFrameRequested(providerId:intent:)``.
    /// Answers whether one was waiting.
    @discardableResult
    public func openProviderFrame(intent: String) -> Bool {
        inner.openProviderFrame(intent: intent)
    }

    /// Whether session `intent`'s provider waits for its screen to be opened,
    /// so the notice can be shown again after redrawing.
    public func fundingFrameWaiting(intent: String) -> Bool {
        inner.fundingFrameWaiting(intent: intent)
    }

    /// The progress the host draws for session `intent`.
    public func fundingProgress(intent: String) -> FundingProgress? {
        inner.fundingProgress(intent: intent)
    }

    /// What session `intent`'s overlay offers for the selection last
    /// reported, `nil` once the overlay closed.
    public func fundingOptions(intent: String) -> FundingOptions? {
        inner.fundingOptions(intent: intent)
    }

    /// The latest quote list for session `intent`.
    public func fundingQuotes(intent: String) -> FundingQuoteList? {
        inner.fundingQuotes(intent: intent)
    }

    /// Every session the core announced, with its progress, newest first.
    public func fundingEntries() -> [FundingBookEntry] {
        inner.fundingEntries()
    }

    /// Offer the providers the remote configuration names, in order, each
    /// without a TLD (`fundtest-provider`): the core reads it on the network
    /// it is connected to, and skips a name that carries one. Call it on
    /// every remote config refresh: a call listing what the last one did
    /// changes nothing.
    public func setFundingProviderConfig(publishedNames: [String]) {
        inner.setFundingProviderConfig(publishedNames: publishedNames)
    }

    /// Ask every provider routing the selected rail to price `amount` for
    /// session `intent`, on the rail, asset, network and country last
    /// reported with ``selectFundingOptions(intent:selection:)``. The list is
    /// read with ``fundingQuotes(intent:)`` on
    /// ``FundingHostBridge/fundingChanged(intent:kind:)``
    /// and is asked for again every minute until the session is handed to a
    /// provider, ends or leaves the overlay, or another ask replaces it; an
    /// unchanged ask keeps the running request. Returns the request id every
    /// list of this request carries, `nil` while the selection names no asset
    /// or `amount` is zero.
    @discardableResult
    public func getFundingQuote(intent: String, amount: U128) -> UInt64? {
        inner.getFundingQuote(intent: intent, amount: amount)
    }

    /// Hand session `intent` to the best quote of request `requestId` as soon
    /// as every provider has answered. Going back, a new ask or another
    /// selection cancels it, as ``cancelFundingAutoStart(intent:)`` does.
    public func startFundingWhenQuoted(intent: String, requestId: UInt64) {
        inner.startFundingWhenQuoted(intent: intent, requestId: requestId)
    }

    /// Stop session `intent` from starting on its best quote.
    public func cancelFundingAutoStart(intent: String) {
        inner.cancelFundingAutoStart(intent: intent)
    }

    /// What is wrong with `amount` for session `intent`'s selection, given
    /// the `spendable` balance on a withdrawal; `nil` when nothing is.
    public func fundingAmountIssue(intent: String, amount: U128, spendable: U128?) -> FundingAmountIssue? {
        inner.fundingAmountIssue(intent: intent, amount: amount, spendable: spendable)
    }

    /// Whether any funding provider is offered, so the entry points show.
    /// Read again on ``FundingHostBridge/fundingChanged(intent:kind:)`` with
    /// `.providers`.
    public func fundingAvailable() -> Bool {
        inner.fundingAvailable()
    }

    /// Report the rail, asset, network and country the user has picked in
    /// session `intent`'s overlay, whenever one changes. The countries and
    /// amount range for it are read with ``fundingOptions(intent:)`` on
    /// ``FundingHostBridge/fundingChanged(intent:kind:)``. Ignored
    /// once the overlay has closed.
    public func selectFundingOptions(intent: String, selection: FundingSelection) {
        inner.selectFundingOptions(intent: intent, selection: selection)
    }

    /// Hand open session `intent` to the provider the user chose, on the
    /// quote it was chosen by.
    @discardableResult
    public func selectFundingProvider(
        intent: String,
        providerId: ProductId,
        quoteId: String
    ) async throws -> Bool {
        try await inner.selectFundingProvider(intent: intent, providerId: providerId, quoteId: quoteId)
    }

    /// Install the host's top-up engine. Set-once; answers whether this call
    /// installed it. Call it before opening any product execution.
    @discardableResult
    public func setTopUp(_ topUp: TopUpHostBridge) -> Bool {
        let adapter = TopUpCallbackAdapter(bridge: topUp)
        guard inner.setTopUpCallbacks(callbacks: adapter) else { return false }
        topUpRetainer = adapter
        return true
    }

    /// Push a status the engine reported for `productId`'s top-up `id`,
    /// which the core asked to follow through `followTopUp`.
    public func notifyTopUpStatus(productId: ProductId, id: Data, status: HostPaymentTopUpStatusSubscribeItem) throws {
        try inner.notifyTopUpStatus(productId: productId, id: id, status: status)
    }

    /// Install the host's payment engine. Set-once; answers whether this call
    /// installed it. Call it before opening any product execution.
    @discardableResult
    public func setPayments(_ payments: PaymentHostBridge) -> Bool {
        let adapter = PaymentCallbackAdapter(bridge: payments)
        guard inner.setPaymentCallbacks(callbacks: adapter) else { return false }
        paymentsRetainer = adapter
        return true
    }

    /// Push a status the engine reported for `productId`'s payment `id`,
    /// which the core asked to follow through `followPayment`.
    public func notifyPaymentStatus(productId: ProductId, id: Data, status: HostPaymentStatusSubscribeItem) throws {
        try inner.notifyPaymentStatus(productId: productId, id: id, status: status)
    }

    /// Install the host's balance view. Set-once; answers whether this call
    /// installed it. Call it before opening any product execution.
    @discardableResult
    public func setBalance(_ balance: BalanceHostBridge) -> Bool {
        let adapter = BalanceCallbackAdapter(bridge: balance)
        guard inner.setBalanceCallbacks(callbacks: adapter) else { return false }
        balanceRetainer = adapter
        return true
    }

    /// Push the user's spendable balance, a decimal string of CASH units,
    /// while the core follows it through `followBalance`.
    public func notifyBalance(available: U128) {
        inner.notifyBalance(available: available)
    }

    /// Open one App connection for a product.
    /// Pass `chat` to install the host's Chat adapter; hosts without the Chat
    /// modality omit it. Pass `game` to hold game reminders, and omit it
    /// where the host cannot. A worker opens its execution through its `WorkerAttempt`.
    /// Throws if the stack does not serve `productId`.
    public func openAppExecution(
        bridge: HostBridge,
        productId: ProductId,
        chat: ChatHostBridge? = nil,
        game: GameHostBridge? = nil,
        media: NativeMediaCallbacks? = nil
    ) throws -> TrUAPIProductExecution {
        try TrUAPIProductExecution(
            bridge: bridge, chat: chat, game: game, media: media, coreGroup: coreGroup, productId: productId
        ) { callbacks in
            try inner.openAppExecution(productId: productId, callbacks: callbacks)
        }
    }

    /// Open one Widget connection for a product. Native Media is only installed for Apps and Workers.
    public func openWidgetExecution(
        bridge: HostBridge,
        productId: ProductId,
        chat: ChatHostBridge? = nil,
        game: GameHostBridge? = nil
    ) throws -> TrUAPIProductExecution {
        try TrUAPIProductExecution(
            bridge: bridge, chat: chat, game: game, media: nil, coreGroup: coreGroup, productId: productId
        ) { callbacks in
            try inner.openWidgetExecution(productId: productId, callbacks: callbacks)
        }
    }

    public func permissionAuthorizationProducts() async throws -> [String] {
        try await inner.permissionAuthorizationProducts()
    }

    public func permissionAuthorizationRevision(productId: ProductId) throws -> UInt64 {
        try inner.permissionAuthorizationRevision(productId: productId)
    }

    public func setPermissionAuthorizationStatusIfCurrent(
        productId: ProductId,
        request: PermissionAuthorizationRequest,
        status: PermissionAuthorizationStatus,
        revision: UInt64
    ) async throws -> Bool {
        try await inner.setPermissionAuthorizationStatusIfCurrent(
            productId: productId, request: request, status: status, revision: revision
        )
    }

    public func permissionAuthorizations(productId: ProductId) async throws -> [PermissionAuthorizationEntry] {
        try await inner.permissionAuthorizations(productId: productId)
    }

    public func permissionAuthorizationStatus(
        productId: ProductId,
        request: PermissionAuthorizationRequest
    ) async throws -> PermissionAuthorizationStatus {
        try await inner.permissionAuthorizationStatus(productId: productId, request: request)
    }

    public func permissionAuthorizationStatuses(
        productId: ProductId,
        requests: [PermissionAuthorizationRequest]
    ) async throws -> [PermissionAuthorizationStatus] {
        try await inner.permissionAuthorizationStatuses(productId: productId, requests: requests)
    }

    public func setPermissionAuthorizationStatus(
        productId: ProductId,
        request: PermissionAuthorizationRequest,
        status: PermissionAuthorizationStatus
    ) async throws {
        try await inner.setPermissionAuthorizationStatus(productId: productId, request: request, status: status)
    }

    public func importPermissionAuthorizations(
        productId: ProductId,
        entries: [PermissionAuthorizationEntry]
    ) async throws -> [PermissionAuthorizationEntry] {
        try await inner.importPermissionAuthorizations(productId: productId, entries: entries)
    }

    public func disconnect() {
        inner.disconnect()
    }

    /// All durable registrations; inspect `syncPending` before synchronizing.
    public func receivingPending() async throws -> [ReceivingRegistration] {
        try await inner.receivingPending()
    }

    public func receivingSynchronized(productId: String, revision: UInt64) async throws -> Bool {
        try await inner.receivingSynchronized(productId: productId, revision: revision)
    }

    public func receivingIngest(
        productId: String, revision: UInt64, watchId: String,
        actualGenesis: String, actualChannel: String, actualTopics: [String], frame: Data
    ) async throws -> [ReceivingEvent] {
        try await inner.receivingIngest(productId: productId, revision: revision, watchId: watchId,
                                        actualGenesis: actualGenesis, actualChannel: actualChannel, actualTopics: actualTopics, frame: frame)
    }

    public func receivingIngestStatement(
        productId: String, revision: UInt64, watchId: String,
        actualGenesis: String, statement: Data
    ) async throws -> [ReceivingEvent] {
        try await inner.receivingIngestStatement(productId: productId, revision: revision, watchId: watchId,
                                                 actualGenesis: actualGenesis, statement: statement)
    }

    /// Reserve a display only after the core rechecks current authority and receipts.
    public func receivingPrepareDisplay(productId: String, revision: UInt64, eventId: String) async throws -> ReceivingEvent? {
        try await inner.receivingPrepareDisplay(productId: productId, revision: revision, eventId: eventId)
    }

    /// Read-only authorization before opening a verified product, with sequence zero.
    public func receivingValidateActivation(productId: String, revision: UInt64, eventId: String) async throws -> ReceivingEvent? {
        try await inner.receivingValidateActivation(productId: productId, revision: revision, eventId: eventId)
    }

    public func receivingConfirmDisplay(productId: String, revision: UInt64, eventId: String) async throws {
        try await inner.receivingConfirmDisplay(productId: productId, revision: revision, eventId: eventId)
    }

    /// Clear only an explicitly failed display; an unknown outcome remains pending.
    public func receivingCancelDisplay(productId: String, revision: UInt64, eventId: String) async throws {
        try await inner.receivingCancelDisplay(productId: productId, revision: revision, eventId: eventId)
    }

    public func receivingActivate(productId: String, revision: UInt64, eventId: String) async throws -> ReceivingEvent? {
        try await inner.receivingActivate(productId: productId, revision: revision, eventId: eventId)
    }

    public func receivingRevoke(productId: String) async throws {
        try await inner.receivingRevoke(productId: productId)
    }

    public func receivingMarkTransportChanged(productId: String) async throws {
        try await inner.receivingMarkTransportChanged(productId: productId)
    }

    /// Refresh persisted policy in this shared core without prompting or writing.
    public func refreshPermissionAuthorization(
        productId: ProductId, request: PermissionAuthorizationRequest
    ) async throws {
        try await inner.refreshPermissionAuthorization(productId: productId, request: request)
    }

    /// Keep the worker running until this consumer releases its claim.
    /// Returns nil for a product this stack cannot serve, and for any product
    /// after ``shutdownProductWorkers()``.
    public func claimWorker(productId: ProductId) -> (any WorkerClaim)? {
        inner.claimWorker(productId: productId)
    }

    /// Observe the current startup and its replacements without holding the worker open.
    public func workerExecutionState(productId: ProductId) -> AsyncStream<WorkerState> {
        WorkerStateObserver.stream { observer in
            inner.observeWorkerExecution(productId: productId, observer: observer)
        }
    }

    /// Deliver a press inside a body the product's worker drew. Throws
    /// `ProductRuntimeError.NotConnected` while the worker is not running.
    public func publishWorkerRendererAction(productId: ProductId, action: HostRendererActionSubscribeItem) throws {
        try inner.publishWorkerRendererAction(productId: productId, action: action)
    }

    /// Restart a worker in use after its entry changes.
    public func reloadWorker(productId: ProductId) {
        inner.reloadWorker(productId: productId)
    }

    /// Revoke this session's workers and finish their observations.
    public func shutdownProductWorkers() {
        inner.shutdownProductWorkers()
    }

    /// Forget one product: revoke its grants and Allow once answers, then
    /// remove its values from product storage through
    /// ``HostBridge/clearProductStorage(productId:)`` on the bridge this
    /// runtime was built with. The wallet session and other products are kept.
    /// Stop the product's executions first: a value a running execution
    /// writes after the clear is kept.
    public func clearProductState(productId: ProductId) async throws {
        try await inner.clearProductState(productId: productId)
    }

    /// Tell the pairing host behind `deeplink` that allowance allocation is
    /// under way, so it leaves its QR screen while the allocation runs.
    ///
    /// Answering needs this host's own statement-store allowance, so register
    /// the `WalletSso` renewal target first. The peer's own device statement
    /// account is the other target, read with ``parsePairingDeeplink(deeplink:)``
    /// and tracked before ``establishPairing(deeplink:)`` runs; the allocation
    /// this notice covers is what that call waits on. The returned handle is
    /// owed a ``notifyPairingFailed(announced:reason:)`` if pairing then
    /// fails: the peer has dropped its QR and waits without a deadline of its
    /// own, and the handle holds the responder secret until it is released.
    public func notifyPairingAllowanceAllocation(
        deeplink: String
    ) async throws -> NativeAnnouncedPairing {
        try await inner.notifyPairingAllowanceAllocation(deeplink: deeplink)
    }

    /// Tell a pairing host that already dropped its QR why pairing stopped.
    ///
    /// Takes the handle from
    /// ``notifyPairingAllowanceAllocation(deeplink:)``, so the notice is
    /// signed by the account that already reached that peer even if this
    /// host's signer has rotated since.
    public func notifyPairingFailed(
        announced: NativeAnnouncedPairing,
        reason: String
    ) async throws {
        try await inner.notifyPairingFailed(announced: announced, reason: reason)
    }

    /// Answer a pairing host's handshake deeplink, without serving the session
    /// it opens.
    ///
    /// The answer is signed by this host's own SSO statement identity, so the
    /// `.walletSso` renewal target has to be allocated for it to reach the
    /// Statement Store at all. The peer's device statement account is the
    /// other tracked target, since this host allocates the allowance the peer
    /// authors its own session statements under; read it from the deeplink
    /// with ``parsePairingDeeplink(deeplink:)``. A pairing that fails after
    /// that leaves the peer's target to untrack again, unless the device was
    /// already paired and the target still carries a live pairing.
    ///
    /// A device that pairs here reaches ``HostBridge/devicePaired(device:)``.
    /// Serving the session is ``resumePairing(peer:)``, called with the peer
    /// this host persisted.
    public func establishPairing(deeplink: String) async throws {
        try await inner.establishPairing(deeplink: deeplink)
    }

    /// Serve a paired host's SSO session until it ends.
    ///
    /// Runs for the life of the session, so give it its own task. Only
    /// `.peerDisconnected` authorises dropping the stored pairing; after
    /// `.subscriptionEnded` or a thrown error the peer is still paired and
    /// this can be called again.
    public func resumePairing(peer: PairedSsoPeer) async throws -> ResponderExit {
        try await inner.resumePairing(peer: peer)
    }

    /// Tell a paired host this signing host is ending their SSO session.
    ///
    /// Submits the disconnect notice and nothing else. The local side is the
    /// caller's: cancel that peer's ``resumePairing(peer:)`` task, which
    /// otherwise keeps answering a host this one no longer considers paired,
    /// and untrack its device statement account, which otherwise keeps being
    /// renewed every period. Dropping the stored pairing alone leaves both
    /// running.
    public func disconnectPairedHost(peer: PairedSsoPeer) async throws {
        try await inner.disconnectPairedHost(peer: peer)
    }

    /// Reads the core data that `key` names, for the phone that replaces this
    /// one. Throws unless this phone reported `.handingOver`.
    ///
    /// The app may split the batch into several messages. Each purse must
    /// arrive before or together with its cheques.
    public func exportDeviceTransferData(
        key: CoreDeviceTransferEntityKey
    ) async throws -> CoreDeviceTransferBatch {
        try await inner.exportDeviceTransferData(key: key)
    }

    /// Stores core data that the phone this one replaces sent, and returns once
    /// it is saved. Storing the same batch again changes nothing. Throws while
    /// this phone is `.active` or `.handingOver`, and when no user is signed in.
    public func applyDeviceTransferData(batch: CoreDeviceTransferBatch) async throws {
        try await inner.applyDeviceTransferData(batch: batch)
    }

    /// How many NFT moves are not final yet, including those not sent yet. A
    /// device transfer does not carry them, so warn the user before it starts.
    public func nftMovesInFlight() async throws -> UInt32 {
        try await inner.nftMovesInFlight()
    }

    /// Reports the core database's SQLite version, schema version and file
    /// path.
    public func coreDatabaseStatus() async throws -> DbStatus {
        try await inner.coreDatabaseStatus()
    }

    /// Profile metadata according to the requested freshness and stale-value policy.
    /// At most two values are emitted. Cancellation stops the core observation.
    public func resolvePublicProfile(
        username: String,
        options: PublicProfileResolutionOptions
    ) -> AsyncThrowingStream<PublicProfile, Error> {
        observedStream(PublicProfileStreamObserver.init(continuation:)) { observer in
            inner.observePublicProfile(username: username, options: options, observer: observer)
        }
    }

    /// The image `reference` names, read from Bulletin by the core and checked against its
    /// CID and the image policy. Key a disk cache on ``LoadedImage/contentKey``.
    public func loadImage(reference: ImageReference) async throws -> LoadedImage {
        try await inner.loadImage(reference: reference)
    }

    /// The Pocket collection, pinned cards first, now and after every change.
    /// A read that fails ends the stream with an error; follow it again to
    /// retry.
    public func pocketCards() -> AsyncThrowingStream<[PocketEntry], Error> {
        observedStream(PocketCardsStreamObserver.init(continuation:)) { observer in
            inner.observePocketCards(observer: observer)
        }
    }

    /// Keeps `text` on the device as a material and returns its 32-byte ID, for
    /// resolutions started afterwards to draw without Bulletin. Keep it before
    /// anything resolves the material: a resolution already waiting on Bulletin
    /// for it does not get the kept text. Throws `NativeKeepMaterialError`.
    public func keepMaterial(text: Data) async throws -> Bytes32 {
        try await inner.keepMaterial(text: text)
    }

    /// The materials of `tree`, a saved face or a preview, in `context`: for each
    /// `Materials` node, whether it loads, draws its layers or draws plain.
    /// Unless `floatFilterable`, the shaders filter 32-bit float images
    /// themselves. To resolve a new tree for the same body, start its resolution
    /// before cancelling the old one.
    public func resolveMaterials(tree: RendererNode, context: RenderContext, floatFilterable: Bool) -> MaterialsResolution {
        MaterialsResolution { observer in
            inner.resolveMaterials(tree: tree, context: context, floatFilterable: floatFilterable, observer: observer)
        }
    }

    /// Resolve a live worker's tree and report material fallbacks to the execution that drew it.
    public func resolveMaterials(
        for execution: WorkerExecution, tree: RendererNode, context: RenderContext, floatFilterable: Bool
    ) throws -> MaterialsResolution {
        try MaterialsResolution { observer in
            try inner.resolveWorkerMaterials(
                execution: execution, tree: tree, context: context, floatFilterable: floatFilterable, observer: observer
            )
        }
    }

    /// Adds a card the user approved, with the face they approved it by. An id
    /// or title a product could not use is refused with `PocketAddError`.
    public func addPocketCard(productId: ProductId, cardId: String, title: String, face: RendererNode) async throws {
        try await inner.addPocketCard(productId: productId, cardId: cardId, title: title, face: face)
    }

    /// Removes a card on the user's behalf, unless it is pinned.
    @discardableResult
    public func removePocketCard(productId: ProductId, cardId: String) async throws -> PocketCardRemoval {
        try await inner.removePocketCard(productId: productId, cardId: cardId)
    }

    /// The newest face kept for one side of a card, if one is.
    public func pocketCardFace(
        productId: ProductId,
        cardId: String,
        side: PocketCardSide = .front
    ) async throws -> RendererNode? {
        try await inner.pocketCardFace(productId: productId, cardId: cardId, side: side)
    }

    /// Decides durable transactions from the chain until none is live, then
    /// returns. Await it from the background task
    /// ``HostBridge/durableWorkChanged(pending:)`` asks for; a throw means
    /// recovery stopped early and the task should be retried. Cancelling the
    /// Swift task does not stop the run in the core, so a background task
    /// completes itself from its expiration handler rather than waiting for
    /// this call to return.
    public func runDurableRecovery() async throws {
        try await inner.runDurableRecovery()
    }

    /// Reports whether this phone is the user's active installation. Call it
    /// each time the status differs from the last one reported, starting from
    /// `HostRuntimeConfig.installationStatus`.
    ///
    /// NFT purses work only while this phone is active. When it becomes active
    /// again, the core scans the user's other installations again.
    public func notifyInstallationStatusChanged(status: InstallationStatus) {
        inner.notifyInstallationStatusChanged(status: status)
    }

    public func activateLocalSession(secret: Data, liteUsername: String? = nil) throws {
        try inner.activateLocalSession(secret: secret, liteUsername: liteUsername)
    }

    /// This device's 32-byte X25519 encryption secret, the key behind
    /// `SessionUiInfo.deviceEncPublicKey`.
    public func deviceEncryptionKey() throws -> Data {
        try inner.deviceEncryptionKey()
    }

    public func replaceDeviceEncryptionKey(secret: Data) throws {
        try inner.replaceDeviceEncryptionKey(secret: secret)
    }

    /// Bind one peer to the wallet matching the transport's public keys.
    public func openSsoService(
        ownStatementAccountId: Data,
        ownEncryptionPublicKey: Data
    ) throws -> SsoAccountHolderService {
        try inner.openSsoService(
            ownStatementAccountId: ownStatementAccountId,
            ownEncryptionPublicKey: ownEncryptionPublicKey
        )
    }

    /// Build the SCALE-encoded `Disconnected` message to post over a
    /// session the wallet is ending; record cleanup stays with the wallet.
    public func prepareDisconnectRequest() -> Data {
        inner.prepareDisconnectRequest()
    }

    public func notifyChainResponse(connectionId: UInt32, json: String) {
        inner.notifyChainResponse(connectionId: connectionId, json: json)
    }

    public func notifyChainClosed(connectionId: UInt32) {
        inner.notifyChainClosed(connectionId: connectionId)
    }

    /// Record the accounts renewal should keep allowed on the Statement Store.
    ///
    /// Needs an active session, so call it after
    /// ``activateLocalSession(secret:liteUsername:)`` or after pairing, not at
    /// construction.
    ///
    /// Recipe-shaped targets survive a change of root entropy; a raw
    /// ``StatementRenewalTarget/account(accountId:label:)`` does not, and is
    /// dropped by the next pass after ``activateLocalSession(secret:liteUsername:)``
    /// installs a different identity. Re-track those whenever the identity changes.
    public func trackStatementRenewalTargets(_ targets: [StatementRenewalTarget]) throws {
        try inner.trackStatementRenewalTargets(targets: targets)
    }

    /// The accounts the ledger tracks, in the order they were tracked.
    ///
    /// Needs no active session, so a `BGTaskScheduler` wake can read it on a
    /// cold start before deciding whether a pass is worth running.
    public func statementRenewalTargets() throws -> [TrackedStatementRenewalTarget] {
        try inner.statementRenewalTargets()
    }

    /// The root public key the active identity records its fixed entries under.
    ///
    /// Needs an active session. An entry from ``statementRenewalTargets()``
    /// whose owner is this key, or which has no owner, is one a pass will
    /// renew; any other is one it will prune.
    public func statementRenewalOwnerKey() throws -> Data {
        try inner.statementRenewalOwnerKey()
    }

    /// Stop renewing one fixed statement account, reporting whether the ledger
    /// held it.
    ///
    /// Scoped to the active identity, so it never removes an entry another
    /// identity promised.
    @discardableResult
    public func untrackStatementRenewalAccount(accountId: Data) throws -> Bool {
        try inner.untrackStatementRenewalAccount(accountId: accountId)
    }

    /// Run one renewal pass now, reporting what each tracked target got.
    ///
    /// Submits extrinsics and blocks until they are included, so call it off the
    /// main thread. There is no cancellation: a pass with several targets can
    /// outlast a short background budget, though a target registered before the
    /// process is killed is not lost and reads back as already allocated.
    public func renewStatementAllowances() throws -> StatementRenewalReport {
        try inner.renewStatementAllowances()
    }

    /// Start the in-process renewal loop, for a host that stays resident. A
    /// suspended app stops ticking, so prefer scheduling
    /// ``renewStatementAllowances()``.
    public func startStatementAllowanceRenewal() {
        inner.startStatementAllowanceRenewal()
    }

    /// The in-process loop's own cadence, capped at an hour. Allowances only
    /// stop being renewed at a period boundary and survive it by the chain's
    /// grace window, so a host scheduling one wake-up per period
    /// should read a value under an hour as the boundary approaching rather
    /// than waking hourly.
    public func nextStatementRenewalDelay() -> TimeInterval {
        inner.nextStatementRenewalDelay()
    }

    /// The most recent pass the in-process renewal loop ran.
    ///
    /// `nil` until a pass has run, which is "not yet" rather than healthy.
    /// ``startStatementAllowanceRenewal()`` returns nothing, so a host driving the
    /// loop reads its result here. `slotsExhausted` on the last pass means a
    /// period filled up and an allowance went unrenewed, which retrying cannot
    /// fix and a person may need telling about.
    public func lastStatementRenewalReport() -> StatementRenewalReport? {
        inner.lastStatementRenewalReport()
    }
}

/// Testable surface for one connection-scoped product execution.
public protocol TrUAPIProductExecutionProtocol: AnyObject, Sendable {
    func startWsBridge(bindPort: UInt16) throws -> WsBridgeEndpoint
    func stopWsBridge()
    func close()
    func permissionAuthorizationStatus(
        request: PermissionAuthorizationRequest
    ) async throws -> PermissionAuthorizationStatus
    func authorizeDevicePermission(_ request: HostDevicePermissionRequest) async throws -> Bool
    func setPermissionAuthorizationStatus(
        request: PermissionAuthorizationRequest,
        status: PermissionAuthorizationStatus
    ) async throws
    func notifyThemeChanged(theme: HostThemeSubscribeItem)
    func notifyLocaleChanged(locale: HostLocaleSubscribeItem)
    func notifyStorageChanged(key: String, value: Data?)
    func notifyPreimageChanged(key: Data, value: Data?)
    func notifyChainResponse(connectionId: UInt32, json: String)
    func notifyChainClosed(connectionId: UInt32)
    func sessionChatIdentityKey() throws -> Data?
}

/// One App, Widget, or Worker executable connected to a shared host runtime.
public final class TrUAPIProductExecution: TrUAPIProductExecutionProtocol, @unchecked Sendable {
    private let inner: NativeProductExecution
    private let callbackRetainer: HostCallbacks
    private let chatRetainer: NativeChatCallbacks?
    private let localeObservers: [NSObjectProtocol]
    private let gameRetainer: NativeGameCallbacks?
    private let mediaRetainer: NativeMediaCallbacks?
    fileprivate let registrationId = UUID()
    private let coreGroup: UUID

    fileprivate init(
        bridge: HostBridge,
        chat: ChatHostBridge?,
        game: GameHostBridge?,
        media: NativeMediaCallbacks?,
        coreGroup: UUID,
        productId: ProductId,
        open: (ExecutionCallbacks) throws -> NativeProductExecution
    ) rethrows {
        let adapter = HostCallbackAdapter(bridge: bridge, coreGroup: coreGroup)
        let chatAdapter = chat.map { ChatCallbackAdapter(bridge: $0) }
        let gameAdapter = game.map { GameCallbackAdapter(bridge: $0) }
        callbackRetainer = adapter
        chatRetainer = chatAdapter
        gameRetainer = gameAdapter
        mediaRetainer = media
        self.coreGroup = coreGroup
        let inner = try open(ExecutionCallbacks(host: adapter, chat: chatAdapter, game: gameAdapter, media: media))
        self.inner = inner
        localeObservers = [
            NSLocale.currentLocaleDidChangeNotification,
            NSNotification.Name.NSSystemTimeZoneDidChange,
        ].map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { _ in
                guard let locale = try? adapter.currentLocale() else { return }
                inner.notifyLocaleChanged(locale: locale)
            }
        }
        CoreStorageCoordinator.shared.register(
            self, id: registrationId, group: coreGroup, store: bridge.coreStorage.storageIdentifier, productId: productId
        )
    }

    deinit {
        localeObservers.forEach(NotificationCenter.default.removeObserver)
        CoreStorageCoordinator.shared.unregister(id: registrationId, group: coreGroup)
        inner.shutdown()
    }

    public func startWsBridge(bindPort: UInt16 = 0) throws -> WsBridgeEndpoint {
        try inner.startWsBridge(bindPort: bindPort)
    }

    public func stopWsBridge() {
        inner.stopWsBridge()
    }

    public func isClosed() -> Bool {
        inner.isClosed()
    }

    public func close() {
        localeObservers.forEach(NotificationCenter.default.removeObserver)
        CoreStorageCoordinator.shared.unregister(id: registrationId, group: coreGroup)
        inner.shutdown()
    }

    /// The materials of `tree`, a body this execution's product rendered in
    /// `context`, as ``TrUAPIHostRuntime/resolveMaterials(tree:context:floatFilterable:)``.
    /// A node that falls back is also reported to the product.
    public func resolveMaterials(tree: RendererNode, context: RenderContext, floatFilterable: Bool) -> MaterialsResolution {
        MaterialsResolution { observer in
            inner.resolveMaterials(tree: tree, context: context, floatFilterable: floatFilterable, observer: observer)
        }
    }

    public func permissionAuthorizationStatus(
        request: PermissionAuthorizationRequest
    ) async throws -> PermissionAuthorizationStatus {
        try await inner.permissionAuthorizationStatus(request: request)
    }

    /// Resolves a capability the web view gates itself through the product's
    /// saved, one-use, or prompted decision.
    public func authorizeDevicePermission(_ request: HostDevicePermissionRequest) async throws -> Bool {
        try await inner.authorizeDevicePermission(request: request)
    }

    /// The current exact Calling scope, derived by the core from its authority.
    public func callingPermissionAuthorizationRequest() async throws -> PermissionAuthorizationRequest {
        try await inner.callingPermissionAuthorizationRequest()
    }

    /// Updates the product decision and awaits deferred refresh outside the core gate.
    public func setPermissionAuthorizationStatus(
        request: PermissionAuthorizationRequest,
        status: PermissionAuthorizationStatus
    ) async throws {
        try inner.setPermissionAuthorizationStatus(request: request, status: status)
        // Only await fanout after the native setter has released its core gate.
        if CoreStorageCoordinator.isMediaPermission(request),
           let refresh = CoreStorageCoordinator.shared.pendingRefresh(group: coreGroup) {
            try await refresh.value
        }
    }

    /// Re-read persisted policy without a prompt, a write, or an OS query.
    public func refreshPermissionAuthorization(request: PermissionAuthorizationRequest) async throws {
        try await inner.refreshPermissionAuthorization(request: request)
    }

    public func notifyThemeChanged(theme: HostThemeSubscribeItem) {
        inner.notifyThemeChanged(theme: theme)
    }

    public func notifyLocaleChanged(locale: HostLocaleSubscribeItem) {
        inner.notifyLocaleChanged(locale: locale)
    }

    /// Push a host storage change to active TrUAPI storage subscriptions,
    /// across every execution of the product; `nil` means cleared.
    ///
    /// Only for changes the host makes itself. A write a product made through
    /// TrUAPI already reaches its subscribers, so reporting one here delivers
    /// it twice.
    public func notifyStorageChanged(key: String, value: Data?) {
        inner.notifyStorageChanged(key: key, value: value)
    }

    public func notifyPreimageChanged(key: Data, value: Data?) {
        inner.notifyPreimageChanged(key: key, value: value)
    }

    public func notifyChainResponse(connectionId: UInt32, json: String) {
        inner.notifyChainResponse(connectionId: connectionId, json: json)
    }

    public func notifyChainClosed(connectionId: UInt32) {
        inner.notifyChainClosed(connectionId: connectionId)
    }

    public func sessionChatIdentityKey() throws -> Data? {
        try inner.sessionChatIdentityKey()
    }
}

extension WorkerAttempt {
    /// Open the execution belonging to this startup, with the product and kind fixed by Rust.
    /// Supply the storage scope passed to the runtime that started this attempt.
    public func openExecution(
        bridge: HostBridge,
        storageScope: TrUAPICoreStorageScope,
        chat: ChatHostBridge? = nil,
        game: GameHostBridge? = nil,
        media: NativeMediaCallbacks? = nil
    ) throws -> TrUAPIProductExecution {
        try TrUAPIProductExecution(
            bridge: bridge, chat: chat, game: game, media: media, coreGroup: storageScope.id, productId: productId()
        ) { callbacks in
            try openExecution(callbacks: callbacks)
        }
    }
}

extension WorkerExecution {
    public func render(_ request: ProductRendererRenderRequest) throws -> AsyncThrowingStream<RendererNode, Error> {
        try observedStream(RendererStreamObserver.init(continuation:)) { observer in
            try render(request: request, observer: observer)
        }
    }
}

private func withHostRejection<T>(_ operation: () throws -> T) throws -> T {
    do {
        return try operation()
    } catch let error as HostRejection {
        throw error
    } catch {
        throw HostRejection.Rejected(reason: error.hostRejectionReason)
    }
}

private func withHostRejection<T>(_ operation: () async throws -> T) async throws -> T {
    do {
        return try await operation()
    } catch let error as HostRejection {
        throw error
    } catch {
        throw HostRejection.Rejected(reason: error.hostRejectionReason)
    }
}

extension Error {
    /// Reason text for an error a host threw from a callback.
    ///
    /// A value that is not a `LocalizedError` has no author-written description,
    /// and `localizedDescription` renders it as "The operation couldn't be
    /// completed. (Module.Type error 1.)" — which names the host's module and says
    /// nothing about the failure. That string reaches the product, so prefer what
    /// the host actually wrote.
    var hostRejectionReason: String {
        let reason: String
        if let described = (self as? LocalizedError)?.errorDescription {
            reason = described
        } else if type(of: self) is NSError.Type {
            // Foundation writes these, and the text describes the failure rather
            // than the host's internals.
            reason = localizedDescription
        } else {
            // A plain value's `String(describing:)` prints its stored properties,
            // so only the type name crosses to the product.
            reason = String(describing: type(of: self))
        }
        return String(reason.prefix(hostRejectionReasonMaxCharacters))
    }
}

/// Bounded: the reason reaches the product, and a host message can carry a
/// whole failed statement.
private let hostRejectionReasonMaxCharacters = 256

/// A core stream that `observer` feeds, cancelled when the stream terminates.
private func observedStream<Element, Observer>(
    _ observer: (AsyncThrowingStream<Element, Error>.Continuation) -> Observer,
    _ subscribe: (Observer) throws -> NativeSubscription
) rethrows -> AsyncThrowingStream<Element, Error> {
    let (stream, continuation) = AsyncThrowingStream.makeStream(of: Element.self)
    let subscription = try subscribe(observer(continuation))
    continuation.onTermination = { @Sendable _ in
        subscription.cancel()
    }
    return stream
}

private final class PublicProfileStreamObserver: NativePublicProfileObserver {
    private let continuation: AsyncThrowingStream<PublicProfile, Error>.Continuation

    init(continuation: AsyncThrowingStream<PublicProfile, Error>.Continuation) {
        self.continuation = continuation
    }

    func onProfile(profile: PublicProfile) {
        continuation.yield(profile)
    }

    func onComplete() {
        continuation.finish()
    }

    func onError(error: PublicProfileError) {
        continuation.finish(throwing: error)
    }
}

private final class RendererStreamObserver: RendererObserver, @unchecked Sendable {
    private let continuation: AsyncThrowingStream<RendererNode, Error>.Continuation

    init(continuation: AsyncThrowingStream<RendererNode, Error>.Continuation) {
        self.continuation = continuation
    }

    func onUpdate(node: RendererNode) {
        continuation.yield(node)
    }

    func onComplete() {
        continuation.finish()
    }

    /// The product could not serve the render, so the last tree yielded is
    /// partial. Finishing with an error keeps that distinct from a clean end.
    func onError(reason: String) {
        continuation.finish(throwing: RendererStreamError(reason: reason))
    }
}

/// The resolved materials of one tree, now and after each change, and the
/// reports the app makes against them. Cancel it, or let it go, to stop.
public final class MaterialsResolution: @unchecked Sendable {
    /// Each update replaces the last, so only the newest is kept. The tree is
    /// followed until this stream ends or is dropped.
    public let resolved: AsyncStream<ResolvedMaterials>
    private let handle: NativeMaterialsResolution
    private let continuation: AsyncStream<ResolvedMaterials>.Continuation

    fileprivate init(_ subscribe: (NativeMaterialsObserver) throws -> NativeMaterialsResolution) rethrows {
        let (resolved, continuation) = AsyncStream.makeStream(
            of: ResolvedMaterials.self,
            bufferingPolicy: .bufferingNewest(1)
        )
        let handle = try subscribe(MaterialsStreamObserver(continuation: continuation))
        continuation.onTermination = { @Sendable _ in
            handle.cancel()
        }
        self.resolved = resolved
        self.handle = handle
        self.continuation = continuation
    }

    /// Draws node `node` plain for the rest of this resolution: its shader did not
    /// compile (`.unsupported`), or an image argument could not be used
    /// (`checkMaterialImage`'s reason, or `.notFound`).
    public func report(node: UInt32, material: Bytes32?, reason: MaterialFailure) {
        handle.report(node: node, material: material, reason: reason)
    }

    /// Stops following the tree and ends `resolved`.
    public func cancel() {
        continuation.finish()
    }
}

private final class MaterialsStreamObserver: NativeMaterialsObserver, @unchecked Sendable {
    private let continuation: AsyncStream<ResolvedMaterials>.Continuation

    init(continuation: AsyncStream<ResolvedMaterials>.Continuation) {
        self.continuation = continuation
    }

    func onResolved(materials: ResolvedMaterials) {
        continuation.yield(materials)
    }
}

private final class PocketCardsStreamObserver: NativePocketObserver, @unchecked Sendable {
    private let continuation: AsyncThrowingStream<[PocketEntry], Error>.Continuation

    init(continuation: AsyncThrowingStream<[PocketEntry], Error>.Continuation) {
        self.continuation = continuation
    }

    func onCards(cards: [PocketEntry]) {
        continuation.yield(cards)
    }

    func onError(reason: String) {
        continuation.finish(throwing: HostRejection.Rejected(reason: reason))
    }
}

/// A render the product declined or could not encode.
public struct RendererStreamError: Error, CustomStringConvertible {
    /// Why the product ended the render.
    public let reason: String

    public var description: String { reason }
}
