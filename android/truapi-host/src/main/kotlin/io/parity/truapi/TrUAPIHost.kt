// TrUAPIHost - Android host adapter.
//
// The Rust core (compiled to `libtruapi.so` and surfaced via UniFFI in
// `src/main/kotlin/generated/uniffi/truapi/truapi.kt`) owns the
// wire protocol, request routing, subscription lifecycle, and platform trait
// dispatch.
//
// This file exposes:
//
//   * `HostBridge` - the Kotlin-friendly callback interface the embedding app
//     implements. It splits device and remote permissions, mirroring the
//     `Permissions` platform trait in the Rust core.
//   * `HostStorage` / `HostCoreStorage` - the product-scoped and core-owned
//     key-value backends the host persists.
//   * `TrUAPIHostRuntime` / `TrUAPIProductExecution` - process-owned host state
//     and independently scoped product connections.
//   * `LocalhostBridgeBootstrap` - private endpoint configuration consumed by
//     the shared browser container before product scripts run.
//
// Products running inside a `WebView` connect to the Rust core via the
// localhost WebSocket bridge. Start it with `execution.startWsBridge()` and load
// the product page after injecting `LocalhostBridgeBootstrap.script(...)` and
// `ContainerScriptBundle.load(...)` at document start. The container publishes
// `window.__HOST_API_TRANSPORT__`.

package io.parity.truapi

import java.util.Locale
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ProducerScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import uniffi.truapi.ChatFeedOutcome
import uniffi.truapi.ChatFeedUpdate
import uniffi.truapi.ChatMessageContent
import uniffi.truapi.RenderContext
import uniffi.truapi.NativeMaterialsObserver
import uniffi.truapi.NativeMaterialsResolution
import uniffi.truapi.ResolvedMaterials
import uniffi.truapi.MaterialFailure
import uniffi.truapi.ChatRoom
import uniffi.truapi.ChatRoomChangeOutcome
import uniffi.truapi.ChatRoomConfig
import uniffi.truapi.ChatRoomFooter
import uniffi.truapi.ChatRoomMetadata
import uniffi.truapi.ChatRoomParticipation
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.ChatRoomState
import uniffi.truapi.HostRemindNextGameResponse
import uniffi.truapi.HostRendererActionSubscribeItem
import uniffi.truapi.HostChatCreateRoomException
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.HostFeatureSupportedRequest
import uniffi.truapi.HostLocaleSubscribeItem
import uniffi.truapi.HostLocaleLocalizeTimestampsRequest
import uniffi.truapi.HostLocaleLocalizeTimestampsResponse
import uniffi.truapi.HostLocaleLocalizedTimestamp
import uniffi.truapi.HostPushNotificationRequest
import uniffi.truapi.NotificationActivation
import uniffi.truapi.RemotePermission
import uniffi.truapi.RemotePermissionRequest
import uniffi.truapi.RendererNode
import uniffi.truapi.HostThemeSubscribeItem
import uniffi.truapi.ThemeName
import uniffi.truapi.ThemeVariant
import uniffi.truapi.NativeChatFilePickRequest
import uniffi.truapi.NativeChatPickedFile
import uniffi.truapi.NativeChatFileExportRequest
import uniffi.truapi.NativeCoinageRequest
import uniffi.truapi.NativeCoinageResponse
import uniffi.truapi.NativeCoinageCallbacks
import uniffi.truapi.NativeCoinageCallbackResult
import uniffi.truapi.AuthState
import uniffi.truapi.PermissionAuthorizationRequest
import uniffi.truapi.PermissionAuthorizationEntry
import uniffi.truapi.PermissionAuthorizationStatus
import uniffi.truapi.PermissionDecision
import uniffi.truapi.UserConfirmationReview
import uniffi.truapi.DbStatus
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.HostCallbacks
import uniffi.truapi.ChatBotRegistrationStatus
import uniffi.truapi.NativeChatCallbacks
import uniffi.truapi.NativeCoreDatabaseException
import uniffi.truapi.RecoveryException
import uniffi.truapi.ImageException
import uniffi.truapi.ImageReference
import uniffi.truapi.LoadedImage
import uniffi.truapi.PublicProfile
import uniffi.truapi.PublicProfileException
import uniffi.truapi.PublicProfileResolutionOptions
import uniffi.truapi.ChatRoomRegistrationStatus
import uniffi.truapi.NativeGameCallbacks
import uniffi.truapi.NativePocketObserver
import uniffi.truapi.NativePublicProfileObserver
import uniffi.truapi.ProductRendererRenderRequest
import uniffi.truapi.RendererObserver
import uniffi.truapi.NativeSubscription
import uniffi.truapi.PocketAddException
import uniffi.truapi.PocketCardRemoval
import uniffi.truapi.PocketCardSide
import uniffi.truapi.PocketEntry
import uniffi.truapi.DevicePermissionStatus
import uniffi.truapi.ExecutionCallbacks
import uniffi.truapi.ExpandedCardCoverOutcome
import uniffi.truapi.ExpandedCardTurnOutcome
import uniffi.truapi.ExtensionVersionMap
import uniffi.truapi.NativeProductExecution
import uniffi.truapi.NativeTrUApiHostRuntime
import uniffi.truapi.WorkerEngine
import uniffi.truapi.WorkerState
import uniffi.truapi.WorkerExecution
import uniffi.truapi.WorkerObserver
import uniffi.truapi.NativeAnnouncedPairing
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.ResponderExit
import uniffi.truapi.SsoAccountHolderService
import uniffi.truapi.ProductRuntimeException
import uniffi.truapi.HostNavigateToException
import uniffi.truapi.HostRejection
import uniffi.truapi.HostLocalStorageReadException
import uniffi.truapi.localhostBridgeBootstrapScript
import uniffi.truapi.NativeRuntimeConfigException
import uniffi.truapi.StatementRenewalTarget
import uniffi.truapi.TrackedStatementRenewalTarget
import uniffi.truapi.StatementRenewalReport
import uniffi.truapi.WsBridgeEndpoint
import uniffi.truapi.WsBridgeStartException
import uniffi.truapi.HostRuntimeConfig
import uniffi.truapi.ProductExecutionConfig
import uniffi.truapi.ProductId
import uniffi.truapi.HostContactLookup
import uniffi.truapi.HostContactMatches
import uniffi.truapi.HostContactPick
import uniffi.truapi.HostContactUsernames
import uniffi.truapi.ContactSelection
import uniffi.truapi.HostContactsPick
import uniffi.truapi.PlacedContactLabels
import uniffi.truapi.HostContactsPlaceLabelsException
import uniffi.truapi.NativeContactsCallbacks
import uniffi.truapi.SsoRequestOutcome
import uniffi.truapi.ReceivingAuthority
import uniffi.truapi.ReceivingWatch
import uniffi.truapi.ReceivingRegistration
import uniffi.truapi.ReceivingEvent
import uniffi.truapi.CancelConfirmation
import uniffi.truapi.CancelOutcome
import uniffi.truapi.CancelTerms
import uniffi.truapi.FundingAmountIssue
import uniffi.truapi.FundingBookEntry
import uniffi.truapi.FundingChangeKind
import uniffi.truapi.FundingDirection
import uniffi.truapi.FundingFrameOutcome
import uniffi.truapi.FundingFrameTarget
import uniffi.truapi.FundingOptions
import uniffi.truapi.FundingPresentOutcome
import uniffi.truapi.FundingProgress
import uniffi.truapi.FundingQuoteList
import uniffi.truapi.FundingSelection
import uniffi.truapi.FundingSession
import uniffi.truapi.FundingSessionSummary
import uniffi.truapi.NativeFundingCallbacks
import uniffi.truapi.U128
import uniffi.truapi.HostPaymentException
import uniffi.truapi.HostPaymentRequest
import uniffi.truapi.HostPaymentStatusSubscribeException
import uniffi.truapi.HostPaymentStatusSubscribeItem
import uniffi.truapi.HostPaymentTopUpException
import uniffi.truapi.HostPaymentTopUpRequest
import uniffi.truapi.HostPaymentTopUpStatusSubscribeException
import uniffi.truapi.HostPaymentTopUpStatusSubscribeItem
import uniffi.truapi.HostScan
import uniffi.truapi.HostScannerScanRequest
import uniffi.truapi.NativeBalanceCallbacks
import uniffi.truapi.NativePaymentCallbacks
import uniffi.truapi.NativeScannerCallbacks
import uniffi.truapi.NativeTopUpCallbacks
import uniffi.truapi.ExecutableKind
import uniffi.truapi.ImageSource
import uniffi.truapi.InstallationStatus
import uniffi.truapi.CoreDeviceTransferBatch
import uniffi.truapi.CoreDeviceTransferEntityKey
import uniffi.truapi.chatRoomIconText
import uniffi.truapi.NativeMediaCallbacks

/** Package metadata. */
object TrUAPIHost {
    const val VERSION = "0.1.0"
}

/**
 * Product-scoped key-value storage the host provides to the Rust core. Throws
 * [HostLocalStorageReadException] to signal quota exhaustion or unknown failure; the
 * variants are the v0.1 `HostLocalStorageReadError` wire shape. Every key names
 * the product that owns the value; a store kept per product finds that owner
 * with `productStorageKeyOwner`.
 */
interface HostStorage {
    @Throws(HostLocalStorageReadException::class)
    suspend fun read(key: String): ByteArray?

    @Throws(HostLocalStorageReadException::class)
    suspend fun write(key: String, value: ByteArray)

    @Throws(HostLocalStorageReadException::class)
    suspend fun clear(key: String)

    /**
     * Every stored key that starts with [prefix], in any order. [prefix] names
     * one product, so a store kept per product lists that product's store.
     */
    @Throws(HostLocalStorageReadException::class)
    suspend fun keys(prefix: String): List<String>
}

/**
 * Core-owned asynchronous storage for the runtime. The core writes auth
 * sessions, pairing identity, and persisted permission decisions here; keys
 * are SCALE-encoded `CoreStorageKey` values. Throws [HostRejection] on failure.
 *
 * This is separate from the synchronous `uniffi.truapi.HostCoreStorage`
 * passed to [CoreRemoteConfigStore.open] for Remote Config overrides.
 */
interface HostCoreStorage {
    /**
     * Stable physical-store namespace, including any account/tenant prefix.
     * Distinct adapters accessing the same physical slots MUST use the same value.
     * All access to those slots must go through the SDK's coordinated callbacks.
     */
    val storageIdentifier: String

    @Throws(HostRejection::class)
    suspend fun read(key: ByteArray): ByteArray?

    @Throws(HostRejection::class)
    suspend fun write(key: ByteArray, value: ByteArray)

    @Throws(HostRejection::class)
    suspend fun clear(key: ByteArray)

    /** Enumerate existing core keys; permission settings must include historical grants. */
    @Throws(HostRejection::class)
    suspend fun keys(): List<ByteArray> =
        throw HostRejection.Rejected("core storage key enumeration is unsupported")
}

/**
 * Host-private immutable attachment custody. Marshal trusted selection/export UI
 * to the main thread. Never expose source/export handles or bytes to a guest.
 * Empty selection/null export means user cancellation, never unavailability.
 */
interface NativeChatFilesHost {
    @Throws(HostRejection::class)
    suspend fun pickChatFiles(request: NativeChatFilePickRequest): List<NativeChatPickedFile> =
        throw HostRejection.Rejected("native Chat files unavailable")

    @Throws(HostRejection::class)
    suspend fun readChatFile(sourceId: String, offset: ULong, length: UInt): ByteArray =
        throw HostRejection.Rejected("native Chat files unavailable")

    @Throws(HostRejection::class)
    suspend fun releaseChatFile(sourceId: String): Unit =
        throw HostRejection.Rejected("native Chat files unavailable")

    @Throws(HostRejection::class)
    suspend fun beginChatFileExport(request: NativeChatFileExportRequest): String? =
        throw HostRejection.Rejected("native Chat files unavailable")

    @Throws(HostRejection::class)
    suspend fun writeChatFileExport(exportId: String, offset: ULong, data: ByteArray): Unit =
        throw HostRejection.Rejected("native Chat files unavailable")

    @Throws(HostRejection::class)
    suspend fun finishChatFileExport(exportId: String): Unit =
        throw HostRejection.Rejected("native Chat files unavailable")

    @Throws(HostRejection::class)
    suspend fun cancelChatFileExport(exportId: String): Unit =
        throw HostRejection.Rejected("native Chat files unavailable")
}

/**
 * Optional process-wide native custody, registered at runtime construction.
 * Omit only when the built-in Rust wallet owns custody. A registered native
 * wallet stays installed while locked or unavailable; failures never permit fallback.
 */
interface NativeCoinageHost {
    /** Host-private operation. Return sanitized failures; never expose bearer material. */
    @Throws(HostRejection::class)
    suspend fun nativeCoinage(request: NativeCoinageRequest): NativeCoinageResponse
}

/**
 * Host-side callback bundle that the Rust core invokes for capabilities the
 * native shell owns. The interface mirrors the underlying UniFFI surface but
 * keeps the permission split explicit:
 *
 *   * [devicePermission] handles camera / mic / push prompts and similar
 *     OS-scoped grants.
 *   * [remotePermission] handles per-product capabilities requested by the
 *     application running inside the WebView.
 *
 * Embedders render the typed request values in their own UI, then report the
 * user's decision as a `PermissionDecision`.
 *
 * Callbacks can run on the shared background bridge executor.
 * Suspend callbacks while waiting for a decision; blocking their thread stalls
 * other TrUAPI traffic. Synchronous callbacks must return promptly. Run UI work
 * on the main thread, for example with `withContext(Dispatchers.Main) { ... }`.
 */
interface HostBridge : NativeChatFilesHost {
    /** Override on the process bridge if it caches canonical permission decisions. */
    fun permissionAuthorizationsChanged(productId: String) {}

    /** Lifecycle logger. Marker is a stable slug, detail is free-form. */
    fun onCoreLog(marker: String, detail: String) {}

    /**
     * Structured lifecycle fact. Marker is the same stable slug [onCoreLog]
     * carries, and each attribute is a key the core names with a label, a
     * count or a condition under it. Hand these to the reporter as attributes,
     * so a marker can be grouped and filtered by what it carries. Every
     * marker here is listed in the table `coreMarkers()` returns, and its class
     * decides what the host may do with it, exactly as for a log line.
     */
    fun onCoreEvent(marker: String, attributes: List<CoreAttribute>) {}

    /**
     * Open a URL in the system browser, suspending for any approval on the main thread.
     */
    @Throws(HostNavigateToException::class)
    suspend fun navigateTo(url: String)

    /**
     * Deliver a push notification and return the host-assigned notification
     * id. Run any UI work on the main thread.
     */
    @Throws(HostRejection::class)
    suspend fun pushNotification(request: HostPushNotificationRequest): UInt = 0u

    /** Cancel a previously scheduled notification id. */
    @Throws(HostRejection::class)
    fun cancelNotification(id: UInt) {}

    /** Resident bridge returns current host scope even with products closed.
     * Product bridge returns immutable verified artifact/account scope captured at execution creation. */
    suspend fun receiverAuthority(productId: String): ReceivingAuthority? = null

    /** Receiving consent is distinct from OS notification permission. */
    suspend fun receiverConsent(authority: ReceivingAuthority, watches: List<ReceivingWatch>): Boolean =
        throw HostRejection.Rejected("background receiving unsupported")

    /** Wake synchronization without waiting for a provider or network. */
    suspend fun receiverChanged(): Unit =
        throw HostRejection.Rejected("background receiving unsupported")

    /** Forward to the sole receiving owner, or return null to use the native engine. */
    suspend fun receiverCommand(productId: String, action: UByte, payload: ByteArray): ByteArray? = null

    /** Non-consuming ordered batch (at most 32) for this verified execution. */
    @Throws(HostRejection::class)
    suspend fun activationEvents(): List<NotificationActivation> =
        throw HostRejection.Rejected("notification activation unsupported")

    /** Idempotently acknowledge one sequence in this execution's scope. */
    @Throws(HostRejection::class)
    suspend fun acknowledgeActivation(sequence: ULong): Unit =
        throw HostRejection.Rejected("notification activation unsupported")

    /**
     * Prompt for a device-level permission [product] requested on the main
     * thread, suspending until the user decides. Preserve whether approval
     * applies once or always.
     */
    @Throws(HostRejection::class)
    suspend fun devicePermission(
        product: ProductExecutionConfig,
        request: HostDevicePermissionRequest,
    ): PermissionDecision

    /**
     * Report the OS status of a device capability without prompting. Answer from
     * `ContextCompat.checkSelfPermission` and friends.
     *
     * The core calls this before every device-permission request and status
     * read, so it must not show UI. A capability with no OS gate on Android
     * answers [DevicePermissionStatus.NOT_APPLICABLE], which leaves the stored
     * product decision governing.
     *
     * Note that Android auto-revokes runtime permissions for unused apps, which
     * surfaces here as [DevicePermissionStatus.NOT_DETERMINED]. The core does not
     * treat that as a refusal, so re-requesting is the host's call.
     *
     * Defaults to [DevicePermissionStatus.NOT_APPLICABLE], so an app that does
     * not implement it keeps today's behaviour.
     */
    suspend fun devicePermissionStatus(
        request: HostDevicePermissionRequest,
    ): DevicePermissionStatus = DevicePermissionStatus.NOT_APPLICABLE

    /**
     * Cover (`true`) or uncover (`false`) this execution's expanded card. Answers
     * [ExpandedCardCoverOutcome.NOT_PRESENTED] when the product is not under its
     * card and [ExpandedCardCoverOutcome.USER_MOVING] while the user drags it.
     *
     * Defaults to [ExpandedCardCoverOutcome.UNSUPPORTED], so an app without cards
     * says so instead of pretending it covered one.
     */
    suspend fun setExpandedCardCovered(covered: Boolean): ExpandedCardCoverOutcome =
        ExpandedCardCoverOutcome.UNSUPPORTED

    /**
     * Turn this execution's expanded card so [side] is up. Answers
     * [ExpandedCardTurnOutcome.NO_BACK] when the card has no back to show, and
     * the cover call's outcomes otherwise. Returns without waiting for the
     * animation.
     *
     * Defaults to [ExpandedCardTurnOutcome.UNSUPPORTED], so an app that cannot
     * turn cards says so.
     */
    suspend fun turnExpandedCard(side: PocketCardSide): ExpandedCardTurnOutcome =
        ExpandedCardTurnOutcome.UNSUPPORTED

    /**
     * Prompt for a remote permission bundle [product] requested on the main
     * thread, suspending until the user decides.
     */
    @Throws(HostRejection::class)
    suspend fun remotePermission(
        product: ProductExecutionConfig,
        request: RemotePermission,
    ): PermissionDecision

    /**
     * Observe an auth state change, in transition order: render
     * [AuthState.Pairing] as the pairing QR UI, connected/disconnected as the
     * account badge, and login-failed as a retryable error, unless its kind is
     * [LoginFailureKind.NoFreeAllowanceSlots], which is unlikely to succeed
     * before the period rolls over, so retry should not be the primary action.
     * A pairing host's session activation reports its
     * outcome even when it is the default disconnected, so a host that awaits
     * activation before routing never has to read silence as "signed out";
     * every other emission, and every emission on a host role that has no
     * session activation, happens only when the state actually changes.
     * Invoked on the dispatcher thread; marshal the state to the main thread
     * and return promptly.
     */
    fun authStateChanged(state: AuthState) {}

    /** Open a JSON-RPC chain connection and return a host-assigned id, or null if unsupported. */
    @Throws(HostRejection::class)
    fun chainConnect(genesisHash: ByteArray): UInt? = null

    /** Exact WSS endpoint strings from trusted, current Bulletin configuration. */
    @Throws(HostRejection::class)
    suspend fun allowedHopEndpoints(bulletinGenesisHash: ByteArray): List<String> = emptyList()

    /**
     * Recheck the exact endpoint against live trusted configuration before dialing.
     * Returns null when HOP is unavailable. The id shares chainSend/chainClose
     * and notifyChainResponse/notifyChainClosed.
     */
    @Throws(HostRejection::class)
    fun hopConnect(bulletinGenesisHash: ByteArray, endpoint: String): UInt? = null

    /**
     * Send one JSON-RPC request on a native chain connection. Enqueue it and
     * return without waiting on the network, so requests go out in call order.
     */
    @Throws(HostRejection::class)
    fun chainSend(connectionId: UInt, request: String) {}

    /** Close a native chain connection. Enqueue the close and return without waiting on the network. */
    @Throws(HostRejection::class)
    fun chainClose(connectionId: UInt) {}

    /**
     * Confirm one user-reviewed core action; the review variant picks the
     * prompt (sign payload, sign raw, create transaction, resource allocation,
     * or preimage submit). Present it on the main thread, suspending until the
     * user decides.
     */
    @Throws(HostRejection::class)
    suspend fun confirmUserAction(review: UserConfirmationReview): Boolean = false

    /** Preserve the selected lifetime for identity and account access consent. */
    @Throws(HostRejection::class)
    suspend fun confirmPermission(review: UserConfirmationReview): PermissionDecision =
        if (confirmUserAction(review)) PermissionDecision.ALLOW_ALWAYS else PermissionDecision.DENY

    /** Return the current preimage value for [key], or null for a miss. */
    @Throws(HostRejection::class)
    suspend fun lookupPreimage(key: ByteArray): ByteArray? = null

    /** Exact-name AccountId32 candidates; core verifies dotNS ownership and the People key. */
    @Throws(HostRejection::class)
    suspend fun identityUsernameCandidates(
        username: String,
        peopleChainGenesisHash: ByteArray,
    ): List<ByteArray> = throw HostRejection.Rejected("native identity backend unavailable")

    /** Return the current host theme. Hosts with no named themes report [ThemeName.Default]. */
    @Throws(HostRejection::class)
    fun currentTheme(): HostThemeSubscribeItem =
        HostThemeSubscribeItem(ThemeName.Default, ThemeVariant.DARK)

    /**
     * Return the language this host presents its interface in, as a BCP 47 tag.
     * Hosts with no in-app language picker report the system language.
     */
    @Throws(HostRejection::class)
    fun currentLocale(): HostLocaleSubscribeItem =
        HostLocaleSubscribeItem(Locale.getDefault().toLanguageTag(), ZoneId.systemDefault().id)

    /** Format instants in the requested language and zone, including timestamp-specific DST. */
    @Throws(HostRejection::class)
    suspend fun localizeTimestamps(
        request: HostLocaleLocalizeTimestampsRequest,
    ): HostLocaleLocalizeTimestampsResponse = withHostRejection {
        require(request.languageTag.isNotBlank() && request.timeZone.isNotBlank())
        require(request.timestampsMs.size <= 128 && request.timestampsMs.all { it <= 253_402_300_799_999uL })
        val locale = Locale.Builder().setLanguageTag(request.languageTag).build()
        val zone = ZoneId.of(request.timeZone)
        val time = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale)
        val date = DateTimeFormatter.ofLocalizedDate(FormatStyle.LONG).withLocale(locale)
        val detail = DateTimeFormatter.ofLocalizedDateTime(FormatStyle.FULL, FormatStyle.LONG).withLocale(locale)
        HostLocaleLocalizeTimestampsResponse(request.timestampsMs.map { timestamp ->
            val instant = Instant.ofEpochMilli(timestamp.toLong()).atZone(zone)
            require(instant.year in 1..9999)
            HostLocaleLocalizedTimestamp(
                localDate = instant.toLocalDate().format(DateTimeFormatter.ISO_LOCAL_DATE),
                time = instant.format(time),
                date = instant.format(date),
                dateTime = instant.format(detail),
            )
        })
    }

    /**
     * Answer a feature-support query. Invoked on the dispatcher thread; must
     * return promptly.
     */
    @Throws(HostRejection::class)
    suspend fun featureSupported(request: HostFeatureSupportedRequest): Boolean

    /**
     * The chains this host builds as V5 general transactions, each with its
     * transaction extension pipeline; every other chain is built as V4. The
     * core builds its own extrinsics the same way. Defaults to none.
     */
    @Throws(HostRejection::class)
    suspend fun transactionExtensionVersions(): ExtensionVersionMap = ExtensionVersionMap(chains = emptyList())

    /**
     * The product's worker crashed [crashes] times in a row while it was
     * needed: tell the user that product is not working. The core keeps
     * starting it again, waiting longer each time, so this needs no answer.
     * Can arrive on any thread.
     */
    fun workerCrashing(productId: ProductId, crashes: UInt) {}

    /**
     * A device finished pairing with this signing host.
     *
     * The core has no chat of its own, so announcing the new device to the
     * user's existing contacts is the host's to do. At least once per
     * pairing, and the host keeps its own record of which devices it has
     * already seen: a resumed pairing reports nothing and the core has no
     * list to replay. Arrives on the thread answering the handshake, while
     * the pairing call is still running: marshal the work off rather than
     * announcing it inline.
     */
    fun devicePaired(device: PairedSsoPeer) {}

    /**
     * Whether the core has durable transactions still awaiting a verdict.
     * While [pending] is true, keep a background task running that awaits
     * [TrUAPIHostRuntime.runDurableRecovery]; false means nothing needs it.
     * Reported on change, starting with the state the runtime finds at
     * launch. This runtime-wide callback arrives on a core thread.
     */
    fun durableWorkChanged(pending: Boolean) {}

    /**
     * The 32-byte id of the current app installation, created on first use.
     * NFT purse item keys are derived under it, so it must be the id the host
     * registers for recovery. Runtime-wide, like [durableWorkChanged].
     * Defaults to a rejection for a host that keeps no installation id.
     */
    @Throws(HostRejection::class)
    suspend fun currentInstallation(): ByteArray =
        throw HostRejection.Rejected("this host keeps no installation id")

    /**
     * A value the host keeps encrypted at rest and out of backups, such as in
     * encrypted preferences. Returns null when nothing is stored under [key],
     * and throws when the store cannot be read or the value no longer
     * decrypts. The core keeps secrets here that its database must not hold.
     * Runtime-wide, like [durableWorkChanged]. Defaults to a rejection for a
     * host with no such store, which turns off the features that need it.
     */
    @Throws(HostRejection::class)
    suspend fun encryptedStorageRead(key: ByteArray): ByteArray? =
        throw HostRejection.Rejected("this host keeps no encrypted storage")

    /**
     * Stores [value] under [key], encrypted at rest and excluded from backups,
     * replacing any earlier value. Runtime-wide, like [durableWorkChanged].
     * Defaults to a rejection.
     */
    @Throws(HostRejection::class)
    suspend fun encryptedStorageWrite(key: ByteArray, value: ByteArray): Unit =
        throw HostRejection.Rejected("this host keeps no encrypted storage")

    /**
     * Deletes the value stored under [key]. Deleting nothing succeeds.
     * Runtime-wide, like [durableWorkChanged]. Defaults to a rejection.
     */
    @Throws(HostRejection::class)
    suspend fun encryptedStorageDelete(key: ByteArray): Unit =
        throw HostRejection.Rejected("this host keeps no encrypted storage")

    /**
     * Remove every value [productId] keeps in product storage. Idempotent.
     * Runtime-wide, like [durableWorkChanged]: the core calls it from
     * [TrUAPIHostRuntime.clearProductState], when the product may have no
     * execution and so no bridge of its own. Every key the product owns for
     * a wallet or the signed-out state starts with
     * `truapi:product-storage:v2:<UTF-8 byte length of the id>:<id>:`,
     * so a shared store removes keys with that prefix and a store kept per
     * product drops that product's store. The core removes the product's
     * unscoped `truapi:product-storage:v1:` keys through this bridge's
     * [storage], so a host whose runtime-wide [storage] holds no product
     * values removes those keys here as well.
     * Defaults to a rejection, so clearing the product's state fails on a
     * host that has not implemented it.
     */
    @Throws(HostLocalStorageReadException::class)
    suspend fun clearProductStorage(productId: ProductId): Unit =
        throw HostLocalStorageReadException.Unknown("this host does not clear product storage")

    /** Product-scoped key-value storage for the Rust core. */
    val storage: HostStorage

    /**
     * Host-wide storage for sessions, pairing and permissions. Return an existing
     * backend without I/O or exceptions. The caller may be on the main thread.
     */
    val coreStorage: HostCoreStorage
}

/**
 * Native Chat storage and UI surface. Implement and pass to
 * [TrUAPIHostRuntime.openAppExecution] when the host supports the Chat
 * modality; hosts without it pass nothing.
 *
 * Threading: these run on the process-wide dispatch pool shared by every
 * product execution, so implementations must be safe to enter concurrently.
 * Marshal UI work to the main thread.
 */
interface ChatHostBridge {
    /**
     * Create or resolve a native product Chat room. `roomId` is the id that the
     * core resolved for the room, and every later call names the room with it:
     * the id that the core derived, or, for a product built against the earlier
     * client, the id that the product gave. The core has bounded and normalized
     * these arguments and screened the icon scheme; escaping them for the
     * surface that renders them is still the host's job.
     *
     * A room id is unique only among the rooms of one product, so the host
     * keeps each room under the product and the id. A product built against
     * the earlier client chooses its room ids freely. The host never changes a
     * room that the product does not host: a room of another product with the
     * same id, or a room that the product takes part in as a bot.
     *
     * The icon is the text form of the room icon: empty for no icon, a `data:`
     * URL with a Base64 PNG, JPEG or WebP payload, or the CID of a Bulletin
     * preimage. [chatRoomIconText] makes it from the [ImageSource] of the
     * four-argument [createRoom]; an archive icon has no text form, so it is
     * empty here.
     *
     * The default four-argument [createRoom] calls it for a room with
     * [HOST_DEFAULT_CHAT_ROOM_CONFIG], so a host that keeps only the default
     * configuration implements this one. A host that implements the
     * four-argument [createRoom] needs nothing here. The default refuses the
     * room.
     */
    @Throws(HostRejection::class)
    suspend fun createRoom(roomId: String, name: String, icon: String): ChatRoomRegistrationStatus =
        throw HostRejection.Rejected("this host does not create chat rooms")

    /**
     * Create or resolve a room as the three-argument [createRoom] does, and
     * keep [config] for it in the same step, across restarts, for a new room
     * and for a room that exists. A change of `productSource` discards the
     * stored messages or the cached pages of the room, and its preview.
     *
     * [icon] is an image that the core accepted, or `null` for no icon. The
     * icon of a product built against the earlier client is an inline PNG,
     * JPEG or WebP image or `null`.
     *
     * Throw [HostChatCreateRoomException.UnsupportedConfig] for a
     * configuration the host cannot keep, before it creates or changes
     * anything. The default keeps only [HOST_DEFAULT_CHAT_ROOM_CONFIG]. A
     * host that keeps other configurations also overrides [room] to answer
     * them.
     */
    @Throws(HostChatCreateRoomException::class)
    suspend fun createRoom(
        roomId: String,
        name: String,
        icon: ImageSource?,
        config: ChatRoomConfig,
    ): ChatRoomRegistrationStatus {
        if (config != HOST_DEFAULT_CHAT_ROOM_CONFIG) throw HostChatCreateRoomException.UnsupportedConfig()
        return createRoom(roomId, name, chatRoomIconText(icon))
    }

    /**
     * Register or resolve a native product Chat bot. The core has bounded and
     * normalized these arguments and screened the icon scheme; escaping them
     * for the surface that renders them is still the host's job.
     */
    @Throws(HostRejection::class)
    suspend fun registerBot(botId: String, name: String, icon: String): ChatBotRegistrationStatus

    /**
     * Persist a product-authored message in native Chat storage. Throw for a
     * content variant this host cannot render.
     *
     * The core has bounded and screened every field, but a body passes through
     * byte-for-byte and `ChatFile.sizeBytes` is an unverified product
     * assertion, so escaping and sizing remain the host's job.
     *
     * The returned id is what `ActionTrigger.messageId` carries back, so it
     * must name this message for as long as the host stores it. An id arriving
     * in a `Reaction` or `ReactionRemoved` is product-chosen and untrusted: it
     * may name a message in another room, or none at all.
     *
     * `alt` is the product's one-line description of the message, already
     * trimmed and screened, for places that list it without drawing it.
     */
    @Throws(HostRejection::class)
    suspend fun postMessage(roomId: String, content: ChatMessageContent, alt: String?): String

    /**
     * Set what a product's native Chat room shows below its messages, and keep
     * it until the product sets another. A room without a footer shows the
     * text input.
     */
    @Throws(HostRejection::class)
    suspend fun setRoomFooter(roomId: String, footer: ChatRoomFooter)

    /**
     * Return the current product-scoped native Chat rooms. The default [room]
     * reads the room of each change to a room from this list, so a host that
     * cannot read its rooms throws: an empty list makes the core answer
     * `UnknownRoom` for a room that exists.
     */
    @Throws(HostRejection::class)
    suspend fun listRooms(): List<ChatRoom>

    // The members below have defaults for a host that does not serve the Chat
    // Extension v2 requests yet. The product receives `Unsupported` for each
    // request, with one exception: the host creates a room with the
    // configuration that keeps the behaviour that it serves, and refuses any
    // other before it creates anything.

    /**
     * Return how the product takes part in one room: [ChatRoomState.Unknown]
     * for a room that the product never created, [ChatRoomState.Bot] for a
     * room that it takes part in as a bot, or [ChatRoomState.Hosted] with the
     * configuration of the last `createRoom` of a room that it hosts. The core
     * reads it once before each change to a room. The host looks the room up
     * among the rooms of the product only, and throws when it cannot read its
     * rooms. The default finds the room in [listRooms] and pairs a room that
     * the product hosts with [HOST_DEFAULT_CHAT_ROOM_CONFIG]. A host that
     * serves a Chat Extension v2 request implements [room] with a read of one
     * room, because the default reads the whole room list for each change to
     * a room.
     */
    @Throws(HostRejection::class)
    suspend fun room(roomId: String): ChatRoomState =
        when (listRooms().firstOrNull { it.roomId == roomId }?.participatingAs) {
            null -> ChatRoomState.Unknown
            ChatRoomParticipation.BOT -> ChatRoomState.Bot
            ChatRoomParticipation.ROOM_HOST -> ChatRoomState.Hosted(HOST_DEFAULT_CHAT_ROOM_CONFIG)
        }

    /**
     * Replace the name, description, icon and empty-room text of a room, and
     * answer [ChatRoomChangeOutcome.APPLIED]. The icon change keeps, removes
     * or replaces the icon. The default answers
     * [ChatRoomChangeOutcome.UNSUPPORTED].
     */
    @Throws(HostRejection::class)
    suspend fun setRoomMetadata(roomId: String, metadata: ChatRoomMetadata): ChatRoomChangeOutcome =
        ChatRoomChangeOutcome.UNSUPPORTED

    /**
     * Replace how a room shows in the chat list, and answer
     * [ChatRoomChangeOutcome.APPLIED]. The default answers
     * [ChatRoomChangeOutcome.UNSUPPORTED].
     */
    @Throws(HostRejection::class)
    suspend fun setRoomPreview(roomId: String, preview: ChatRoomPreview): ChatRoomChangeOutcome =
        ChatRoomChangeOutcome.UNSUPPORTED

    /**
     * Delete a room with its messages, cache and declarations, close its
     * screen, and answer [ChatRoomChangeOutcome.APPLIED]. A room that does not
     * exist is not an error. The core has not checked that the product created
     * the room, so the host deletes only a room that the product hosts, and
     * does nothing for any other id. The default answers
     * [ChatRoomChangeOutcome.UNSUPPORTED].
     */
    @Throws(HostRejection::class)
    suspend fun deleteRoom(roomId: String): ChatRoomChangeOutcome = ChatRoomChangeOutcome.UNSUPPORTED

    /**
     * Apply one change to the messages of a room. With [persist] the host
     * stores the change. Without it the host applies the change only to an
     * open room screen and to the chat list preview.
     *
     * Return [ChatFeedOutcome.Applied], or [ChatFeedOutcome.Refused] with the
     * error that names why the host did not apply the change. The product
     * receives that error as its own. Throw only for a failure of the host,
     * which the product receives as `HostFailure`. The default answers
     * [ChatFeedOutcome.Unsupported].
     */
    @Throws(HostRejection::class)
    suspend fun updateFeed(roomId: String, update: ChatFeedUpdate, persist: Boolean): ChatFeedOutcome =
        ChatFeedOutcome.Unsupported
}

private class NativeCoinageCallbackAdapter(private val bridge: NativeCoinageHost) : NativeCoinageCallbacks {
    override suspend fun nativeCoinage(request: NativeCoinageRequest): NativeCoinageCallbackResult =
        withCoinageWalletRejection { NativeCoinageCallbackResult(bridge.nativeCoinage(request)) }
}

/**
 * The configuration of a room that declares nothing: the host stores the
 * messages and serves every part of the room itself. Each read builds a new
 * value, because the generated record is mutable.
 */
val HOST_DEFAULT_CHAT_ROOM_CONFIG: ChatRoomConfig
    get() = ChatRoomConfig(productSource = false, reactionDetails = false)

/**
 * Native game-reminder surface. Implement and pass to
 * [TrUAPIHostRuntime.openAppExecution] when the host can hold reminders;
 * hosts without one pass nothing.
 *
 * The host holds one reminder per product: a schedule replaces the reminder
 * the same product already holds. The core asks for no per-product consent.
 * On every schedule the host asks the OS for the permission that delivers
 * the reminder on that device and then for the calendar, adds the game to
 * the calendar whatever the lead time, keeps the reminder across app kill
 * and reboot, and drops it once the game starts.
 *
 * Threading: both calls suspend, so an implementation may switch to its own
 * dispatcher to answer; implementations must be safe to enter concurrently.
 */
interface GameHostBridge {
    /**
     * Hold [startsAt] (Unix milliseconds, UTC) as the reminder of this product, replacing any it
     * holds, and return what the OS said about each permission the host consulted. Any exception,
     * including a refused calendar or a refused permission that delivers the reminder, reaches
     * the product as a host failure carrying its reason. When the schedule fails, the host drops
     * the reminder this product held.
     */
    @Throws(HostRejection::class)
    suspend fun scheduleReminder(startsAt: ULong): HostRemindNextGameResponse

    /** Drop this product's reminder. Dropping none succeeds. */
    @Throws(HostRejection::class)
    suspend fun cancelReminder()
}

/**
 * Adapter from the public [HostBridge] surface to the generated UniFFI
 * [HostCallbacks] interface. Keeps the public API stable even if uniffi-bindgen
 * renames generated symbols.
 */
private class HostCallbackAdapter(
    private val bridge: HostBridge,
    private val storageGroup: Any,
) : HostCallbacks {
    private val coreStorage = bridge.coreStorage

    // The core declares this and `authStateChanged` infallible, so uniffi has
    // no error type to convert a throw into and panics -- which aborts under
    // `panic = "abort"`. Neither may let a host exception reach the FFI.
    override fun onCoreLog(marker: String, detail: String) {
        runCatching { bridge.onCoreLog(marker, detail) }
    }

    // Infallible across the FFI for the same reason `onCoreLog` is.
    override fun onCoreEvent(marker: String, attributes: List<CoreAttribute>) {
        runCatching { bridge.onCoreEvent(marker, attributes) }
    }

    // Infallible across the FFI for the same reason `onCoreLog` is.
    override fun workerCrashing(productId: ProductId, crashes: UInt) {
        runCatching { bridge.workerCrashing(productId, crashes) }
    }

    override fun permissionAuthorizationsChanged(productId: String) {
        runCatching { bridge.permissionAuthorizationsChanged(productId) }
    }

    // Infallible across the FFI for the same reason `onCoreLog` is.
    override fun devicePaired(device: PairedSsoPeer) {
        runCatching { bridge.devicePaired(device) }
    }

    // Infallible across the FFI for the same reason `onCoreLog` is.
    override fun durableWorkChanged(pending: Boolean) {
        runCatching { bridge.durableWorkChanged(pending) }
    }

    override suspend fun currentInstallation(): ByteArray =
        withHostRejection { bridge.currentInstallation() }

    override suspend fun encryptedStorageRead(key: ByteArray): ByteArray? =
        withHostRejection { bridge.encryptedStorageRead(key) }

    override suspend fun encryptedStorageWrite(key: ByteArray, value: ByteArray) =
        withHostRejection { bridge.encryptedStorageWrite(key, value) }

    override suspend fun encryptedStorageDelete(key: ByteArray) =
        withHostRejection { bridge.encryptedStorageDelete(key) }

    override suspend fun navigateTo(url: String) =
        withNavigateRejection { bridge.navigateTo(url) }

    override suspend fun pushNotification(request: HostPushNotificationRequest): UInt =
        withHostRejection { bridge.pushNotification(request) }

    override fun cancelNotification(id: UInt) =
        withHostRejection { bridge.cancelNotification(id) }

    override suspend fun receiverAuthority(productId: String): ReceivingAuthority? =
        withHostRejection { bridge.receiverAuthority(productId) }

    override suspend fun receiverConsent(authority: ReceivingAuthority, watches: List<ReceivingWatch>): Boolean =
        withHostRejection { bridge.receiverConsent(authority, watches) }

    override suspend fun receiverChanged() =
        withHostRejection { bridge.receiverChanged() }

    override suspend fun receiverCommand(productId: String, action: UByte, payload: ByteArray): ByteArray? =
        withHostRejection { bridge.receiverCommand(productId, action, payload) }

    override suspend fun activationEvents(): List<NotificationActivation> =
        withHostRejection { bridge.activationEvents() }

    override suspend fun acknowledgeActivation(sequence: ULong) =
        withHostRejection { bridge.acknowledgeActivation(sequence) }

    override suspend fun devicePermission(
        product: ProductExecutionConfig,
        request: HostDevicePermissionRequest,
    ): PermissionDecision =
        withHostRejection {
            bridge.devicePermission(product, request)
        }

    override suspend fun devicePermissionStatus(
        request: HostDevicePermissionRequest,
    ): DevicePermissionStatus = withHostRejection { bridge.devicePermissionStatus(request) }

    override suspend fun setExpandedCardCovered(covered: Boolean): ExpandedCardCoverOutcome =
        withHostRejection { bridge.setExpandedCardCovered(covered) }

    override suspend fun turnExpandedCard(side: PocketCardSide): ExpandedCardTurnOutcome =
        withHostRejection { bridge.turnExpandedCard(side) }

    override suspend fun remotePermission(
        product: ProductExecutionConfig,
        request: RemotePermission,
    ): PermissionDecision =
        withHostRejection {
            bridge.remotePermission(product, request)
        }

    override fun authStateChanged(state: AuthState) {
        try {
            bridge.authStateChanged(state)
        } catch (error: Throwable) {
            runCatching {
                bridge.onCoreLog("host.auth_state_changed.threw", error.stackTraceToString())
            }
        }
    }

    override suspend fun coreStorageRead(key: ByteArray): ByteArray? =
        withHostRejection { CoreStorageAccess.serialized(coreStorage, key) { coreStorage.read(key) } }

    override suspend fun coreStorageWrite(key: ByteArray, value: ByteArray) =
        withHostRejection { CoreStorageAccess.serialized(coreStorage, key) { coreStorage.write(key, value) } }

    override suspend fun coreStorageClear(key: ByteArray) =
        withHostRejection { CoreStorageAccess.serialized(coreStorage, key) { coreStorage.clear(key) } }

    override suspend fun compareExchangeCoreStorage(
        key: ByteArray,
        expected: ByteArray?,
        replacement: ByteArray,
        notifyOnSuccess: Boolean,
    ): Boolean = withContext(NonCancellable + Dispatchers.IO) {
        withHostRejection {
            CoreStorageAccess.serialized(coreStorage, key) {
                val current = coreStorage.read(key)
                if (current == null && expected != null || current != null && (expected == null || !current.contentEquals(expected))) {
                    false
                } else {
                    coreStorage.write(key, replacement)
                    if (notifyOnSuccess) enqueueCoreStorageChange(key)
                    true
                }
            }
        }
    }

    private fun enqueueCoreStorageChange(key: ByteArray) {
        CoreStorageAccess.changed(coreStorage, storageGroup, key) {
            onCoreLog("host.permission_refresh.failed", "Permission refresh failed")
        }
    }

    // Infallible, nonblocking, and never reenters a core from the FFI callback.
    override fun coreStorageChanged(key: ByteArray) {
        runCatching { enqueueCoreStorageChange(key) }.onFailure {
            onCoreLog("host.permission_refresh.failed", "Permission refresh failed")
        }
    }

    override suspend fun coreStorageKeys(): List<ByteArray> =
        withHostRejection { coreStorage.keys() }

    override fun chainConnect(genesisHash: ByteArray): UInt? =
        withHostRejection { bridge.chainConnect(genesisHash) }

    override suspend fun allowedHopEndpoints(bulletinGenesisHash: ByteArray): List<String> =
        withHostRejection { bridge.allowedHopEndpoints(bulletinGenesisHash) }

    override fun hopConnect(bulletinGenesisHash: ByteArray, endpoint: String): UInt? =
        withHostRejection { bridge.hopConnect(bulletinGenesisHash, endpoint) }

    override fun chainSend(connectionId: UInt, request: String) =
        withHostRejection { bridge.chainSend(connectionId, request) }

    override fun chainClose(connectionId: UInt) =
        withHostRejection { bridge.chainClose(connectionId) }

    override suspend fun pickChatFiles(request: NativeChatFilePickRequest): List<NativeChatPickedFile> =
        withChatFileRejection { bridge.pickChatFiles(request) }

    override suspend fun readChatFile(sourceId: String, offset: ULong, length: UInt): ByteArray =
        withChatFileRejection { bridge.readChatFile(sourceId, offset, length) }

    override suspend fun releaseChatFile(sourceId: String) =
        withChatFileRejection { bridge.releaseChatFile(sourceId) }

    override suspend fun beginChatFileExport(request: NativeChatFileExportRequest): String? =
        withChatFileRejection { bridge.beginChatFileExport(request) }

    override suspend fun writeChatFileExport(exportId: String, offset: ULong, data: ByteArray) =
        withChatFileRejection { bridge.writeChatFileExport(exportId, offset, data) }

    override suspend fun finishChatFileExport(exportId: String) =
        withChatFileRejection { bridge.finishChatFileExport(exportId) }

    override suspend fun cancelChatFileExport(exportId: String) =
        withChatFileRejection { bridge.cancelChatFileExport(exportId) }

    override suspend fun confirmUserAction(review: UserConfirmationReview): Boolean =
        withHostRejection { bridge.confirmUserAction(review) }

    override suspend fun confirmPermission(review: UserConfirmationReview): PermissionDecision =
        withHostRejection { bridge.confirmPermission(review) }

    override suspend fun lookupPreimage(key: ByteArray): ByteArray? =
        withHostRejection { bridge.lookupPreimage(key) }

    override suspend fun identityUsernameCandidates(
        username: String,
        peopleChainGenesisHash: ByteArray,
    ): List<ByteArray> = withHostRejection {
        bridge.identityUsernameCandidates(username, peopleChainGenesisHash)
    }

    override fun currentTheme(): HostThemeSubscribeItem =
        withHostRejection { bridge.currentTheme() }

    override fun currentLocale(): HostLocaleSubscribeItem =
        withHostRejection { bridge.currentLocale() }

    override suspend fun localizeTimestamps(
        request: HostLocaleLocalizeTimestampsRequest,
    ): HostLocaleLocalizeTimestampsResponse =
        withHostRejection { bridge.localizeTimestamps(request) }

    override suspend fun featureSupported(request: HostFeatureSupportedRequest): Boolean =
        withHostRejection { bridge.featureSupported(request) }

    override suspend fun transactionExtensionVersions(): ExtensionVersionMap =
        withHostRejection { bridge.transactionExtensionVersions() }

    override suspend fun localStorageRead(key: String): ByteArray? =
        withStorageException { bridge.storage.read(key) }

    override suspend fun localStorageWrite(key: String, value: ByteArray) =
        withStorageException { bridge.storage.write(key, value) }

    override suspend fun localStorageClear(key: String) =
        withStorageException { bridge.storage.clear(key) }

    override suspend fun localStorageKeys(prefix: String): List<String> =
        withStorageException { bridge.storage.keys(prefix) }

    override suspend fun clearProductStorage(productId: ProductId) =
        withStorageException { bridge.clearProductStorage(productId) }


}

// A host that throws an exception type its callback does not declare crosses
// the FFI as an unexpected callback error. The Rust core converts those rather
// than aborting, but the reason it receives is then a raw JVM description, so
// each adapter funnels host throws into the declared type here.

// Bounded: this reaches the product as the rejection reason, and a host
// message can carry a whole failed statement.
private fun hostRejectionReason(error: Throwable): String =
    (error.message ?: error.toString()).take(HOST_REJECTION_REASON_MAX_CHARS)

private const val HOST_REJECTION_REASON_MAX_CHARS = 256

private inline fun <T> withCoinageWalletRejection(operation: () -> T): T =
    try {
        operation()
    } catch (cancellation: CancellationException) {
        throw cancellation
    } catch (error: Throwable) {
        throw HostRejection.Rejected("Native Coinage wallet operation failed")
    }

private inline fun <T> withChatFileRejection(operation: () -> T): T =
    try {
        operation()
    } catch (cancellation: CancellationException) {
        throw cancellation
    } catch (error: Throwable) {
        // Provider/filesystem exceptions may contain private paths or handles.
        throw HostRejection.Rejected("native Chat file operation unavailable or failed")
    }

private inline fun <T> withHostRejection(operation: () -> T): T =
    try {
        operation()
    } catch (rejection: HostRejection) {
        throw rejection
    } catch (cancellation: CancellationException) {
        throw cancellation
    } catch (error: Throwable) {
        throw HostRejection.Rejected(hostRejectionReason(error)).apply { initCause(error) }
    }

private inline fun <T> withNavigateRejection(operation: () -> T): T =
    try {
        operation()
    } catch (rejection: HostNavigateToException) {
        throw rejection
    } catch (cancellation: CancellationException) {
        throw cancellation
    } catch (error: Throwable) {
        throw HostNavigateToException.Unknown(hostRejectionReason(error))
            .apply { initCause(error) }
    }

/**
 * Pass a [HostChatCreateRoomException] to the product as it is, and any other
 * exception as [HostChatCreateRoomException.Unknown]. A [HostRejection] keeps
 * the reason that the host wrote.
 */
private inline fun <T> withRoomRejection(operation: () -> T): T =
    try {
        operation()
    } catch (refusal: HostChatCreateRoomException) {
        throw refusal
    } catch (rejection: HostRejection.Rejected) {
        throw HostChatCreateRoomException.Unknown(rejection.reason).apply { initCause(rejection) }
    } catch (cancellation: CancellationException) {
        throw cancellation
    } catch (error: Throwable) {
        throw HostChatCreateRoomException.Unknown(hostRejectionReason(error))
            .apply { initCause(error) }
    }

private inline fun <T> withStorageException(operation: () -> T): T =
    try {
        operation()
    } catch (storage: HostLocalStorageReadException) {
        throw storage
    } catch (cancellation: CancellationException) {
        throw cancellation
    } catch (error: Throwable) {
        throw HostLocalStorageReadException.Unknown(hostRejectionReason(error))
            .apply { initCause(error) }
    }

/**
 * Adapter from the public [ChatHostBridge] surface to the generated UniFFI
 * [NativeChatCallbacks] interface.
 */
private class ChatCallbackAdapter(private val bridge: ChatHostBridge) : NativeChatCallbacks {
    override suspend fun createRoom(
        roomId: String,
        name: String,
        icon: ImageSource?,
        config: ChatRoomConfig,
    ): ChatRoomRegistrationStatus = withRoomRejection { bridge.createRoom(roomId, name, icon, config) }

    override suspend fun registerBot(
        botId: String,
        name: String,
        icon: String,
    ): ChatBotRegistrationStatus = withHostRejection { bridge.registerBot(botId, name, icon) }

    override suspend fun postMessage(roomId: String, content: ChatMessageContent, alt: String?): String =
        withHostRejection { bridge.postMessage(roomId, content, alt) }

    override suspend fun setRoomFooter(roomId: String, footer: ChatRoomFooter) =
        withHostRejection { bridge.setRoomFooter(roomId, footer) }

    override suspend fun listRooms(): List<ChatRoom> = withHostRejection { bridge.listRooms() }

    override suspend fun room(roomId: String): ChatRoomState = withHostRejection { bridge.room(roomId) }

    override suspend fun setRoomMetadata(roomId: String, metadata: ChatRoomMetadata) =
        withHostRejection { bridge.setRoomMetadata(roomId, metadata) }

    override suspend fun setRoomPreview(roomId: String, preview: ChatRoomPreview) =
        withHostRejection { bridge.setRoomPreview(roomId, preview) }

    override suspend fun deleteRoom(roomId: String) = withHostRejection { bridge.deleteRoom(roomId) }

    override suspend fun updateFeed(roomId: String, update: ChatFeedUpdate, persist: Boolean): ChatFeedOutcome =
        withHostRejection { bridge.updateFeed(roomId, update, persist) }
}

/**
 * Native contacts surface: the user's contact list, and the picker drawn over
 * it. Install with [TrUAPIHostRuntime.setContacts], once, because the list
 * belongs to the host and not to any one product. A runtime without one
 * answers `contacts.pick` with `Unsupported`.
 *
 * No account reaches a product: the picker returns the one person the user
 * chose. Usernames reach the core only through [contactUsernames], for the game
 * product. Omit the contacts the user has blocked, from both.
 */
interface ContactsHostBridge {
    /**
     * Resolve one account or null per requested handle, in order, using current
     * unblocked contacts. Hash the 32-byte account with BLAKE2b-256 keyed by
     * [HostContactLookup.handleKey]. This runs inline.
     */
    @Throws(HostRejection::class)
    fun contacts(lookup: HostContactLookup): HostContactMatches

    /**
     * Present the picker on behalf of [productId] and report what the user
     * did. With no contacts, answer [HostContactPick.NoContacts] instead of
     * drawing an empty overlay.
     */
    @Throws(HostRejection::class)
    suspend fun pickContact(productId: ProductId): HostContactPick

    /**
     * List the dotNS usernames of the unblocked contacts the picker would
     * offer, each the bare label with no top-level domain. The core asks only
     * for the game product, so [productId] is not a filter. Runs inline, so
     * answer from what is already in hand. Defaults to
     * [HostContactUsernames.Unsupported].
     */
    @Throws(HostRejection::class)
    fun contactUsernames(productId: ProductId): HostContactUsernames = HostContactUsernames.Unsupported

    /** Edit the complete audience; cancelling does not confirm an empty one. */
    @Throws(HostRejection::class)
    suspend fun pickContacts(productId: ProductId, selection: ContactSelection): HostContactsPick =
        HostContactsPick.Unsupported

    /** Replace names on the host surface without exposing them to products. */
    @Throws(HostContactsPlaceLabelsException::class)
    suspend fun placeContactLabels(productId: ProductId, placed: PlacedContactLabels) {
        throw HostContactsPlaceLabelsException.Unsupported()
    }
}

private class ContactsCallbackAdapter(private val bridge: ContactsHostBridge) : NativeContactsCallbacks {
    override fun contacts(lookup: HostContactLookup): HostContactMatches =
        withHostRejection { bridge.contacts(lookup) }

    override suspend fun pickContact(productId: ProductId): HostContactPick =
        withHostRejection { bridge.pickContact(productId) }

    override fun contactUsernames(productId: ProductId): HostContactUsernames =
        withHostRejection { bridge.contactUsernames(productId) }

    override suspend fun pickContacts(productId: ProductId, selection: ContactSelection): HostContactsPick =
        withHostRejection { bridge.pickContacts(productId, selection) }

    override suspend fun placeContactLabels(productId: ProductId, placed: PlacedContactLabels) {
        try {
            bridge.placeContactLabels(productId, placed)
        } catch (error: HostContactsPlaceLabelsException) {
            throw error
        } catch (cancellation: CancellationException) {
            throw cancellation
        } catch (error: Throwable) {
            throw HostContactsPlaceLabelsException.Unknown("contact label callback failed")
        }
    }
}

/**
 * Draws the viewfinder for `scanner.scan`, following the rules on the core's
 * `ScannerPlatform`. Closes it when the coroutine is cancelled.
 */
interface ScannerHostBridge {
    @Throws(HostRejection::class)
    suspend fun scanCode(
        productId: ProductId,
        executionKind: ExecutableKind,
        request: HostScannerScanRequest,
    ): HostScan
}

private class ScannerCallbackAdapter(private val bridge: ScannerHostBridge) : NativeScannerCallbacks {
    override suspend fun scanCode(
        productId: ProductId,
        executionKind: ExecutableKind,
        request: HostScannerScanRequest,
    ): HostScan = withHostRejection { bridge.scanCode(productId, executionKind, request) }
}

/**
 * Native funding overlay. Install with [TrUAPIHostRuntime.setFunding], once,
 * before any product execution opens. A runtime without one answers Funding
 * requests with `Unsupported`.
 *
 * The session stays open in the core while [presentFunding] suspends, so
 * quote it with [TrUAPIHostRuntime.getFundingQuote] and hand it over with
 * [TrUAPIHostRuntime.selectFundingProvider] or
 * [TrUAPIHostRuntime.startFundingWhenQuoted] before answering
 * [FundingPresentOutcome.STARTED].
 */
interface FundingHostBridge {
    /**
     * Show the overlay for session [intent], opened by [productId] or by the
     * host itself when `null`, on the screen [direction] names, and report
     * whether the user started or dismissed it. [amount] is in CASH units.
     */
    @Throws(HostRejection::class)
    suspend fun presentFunding(
        productId: ProductId?,
        intent: String,
        direction: FundingDirection,
        amount: U128?,
    ): FundingPresentOutcome

    /**
     * Provider [providerId] asked to show a screen for session [intent]. The core holds it until the host calls
     * [TrUAPIHostRuntime.openProviderFrame]: at once while the user looks at that session, otherwise once the user
     * taps a notice that the provider wants to show something. Runs inline on the core's thread, so return promptly.
     */
    fun providerFrameRequested(providerId: ProductId, intent: String)

    /**
     * Show [target] for provider [providerId]'s session [intent] in a frame the host owns, and report how it
     * closed. Called only once the host opened the request [providerFrameRequested] announced. A page is a checked https URL: show its origin, and answer [FundingFrameOutcome.Returned] when it
     * reaches its return URL. What the frame shows around it, such as whether the user still has to send funds,
     * comes from [TrUAPIHostRuntime.fundingProgress]. The core closes the frame through [closeProviderFrame] once
     * the session's payment moved.
     */
    @Throws(HostRejection::class)
    suspend fun presentProviderFrame(
        providerId: ProductId,
        intent: String,
        target: FundingFrameTarget,
    ): FundingFrameOutcome

    /**
     * Close the frame [presentProviderFrame] shows for provider [providerId]'s session [intent], answering that
     * call [FundingFrameOutcome.Closed], and show the session sheet in its place. Does nothing when no frame is
     * open for it. Runs inline on the core's thread, so return promptly.
     */
    fun closeProviderFrame(providerId: ProductId, intent: String)

    /**
     * The country the user is likely in, as an ISO 3166-1 alpha-2 code: the device's coarse location when
     * already permitted, then its SIM or network country, then its locale's region. Never asks for a
     * permission. `null` when nothing says.
     */
    suspend fun detectedCountry(): String?

    /**
     * Funding state the host reads back from [TrUAPIHostRuntime] changed: [kind] says what, [intent] which session,
     * `null` for [FundingChangeKind.PROVIDERS]. The runtime already answers with the new state. Runs inline on the
     * core's thread, so return promptly and read it back elsewhere.
     */
    fun fundingChanged(intent: String?, kind: FundingChangeKind) {}
}

private class FundingCallbackAdapter(private val bridge: FundingHostBridge) : NativeFundingCallbacks {
    override suspend fun presentFunding(
        productId: ProductId?,
        intent: String,
        direction: FundingDirection,
        amount: U128?,
    ): FundingPresentOutcome = withHostRejection { bridge.presentFunding(productId, intent, direction, amount) }

    override suspend fun presentProviderFrame(
        providerId: ProductId,
        intent: String,
        target: FundingFrameTarget,
    ): FundingFrameOutcome = withHostRejection { bridge.presentProviderFrame(providerId, intent, target) }

    // Infallible across the FFI, as `onCoreLog` is.
    override fun providerFrameRequested(providerId: ProductId, intent: String) {
        runCatching { bridge.providerFrameRequested(providerId, intent) }
    }

    // Infallible across the FFI, as `onCoreLog` is.
    override fun closeProviderFrame(providerId: ProductId, intent: String) {
        runCatching { bridge.closeProviderFrame(providerId, intent) }
    }

    // Infallible across the FFI: a host that cannot tell answers no country. A cancelled call stays cancelled.
    override suspend fun detectedCountry(): String? =
        try {
            bridge.detectedCountry()
        } catch (cancellation: CancellationException) {
            throw cancellation
        } catch (error: Throwable) {
            null
        }

    // Infallible across the FFI, as `onCoreLog` is.
    override fun fundingChanged(intent: String?, kind: FundingChangeKind) {
        runCatching { bridge.fundingChanged(intent, kind) }
    }
}

/**
 * Adapter from the public [GameHostBridge] surface to the generated UniFFI
 * [NativeGameCallbacks] interface.
 */
private class GameCallbackAdapter(private val bridge: GameHostBridge) : NativeGameCallbacks {
    override suspend fun scheduleReminder(startsAt: ULong) = withHostRejection { bridge.scheduleReminder(startsAt) }

    override suspend fun cancelReminder() = withHostRejection { bridge.cancelReminder() }
}

/**
 * Native top-up engine, which claims a source's funds into the user's balance.
 * Install with [TrUAPIHostRuntime.setTopUp], once. A runtime without one
 * answers top-ups with `Unsupported`.
 *
 * The core has already checked the session, the source keys and the amount,
 * and hashed the product into every id it passes, so ids never collide across
 * products. The core asks to follow a top-up with [followTopUp]; push what
 * the engine reports with [TrUAPIHostRuntime.notifyTopUpStatus].
 */
interface TopUpHostBridge {
    /**
     * Start top-up [request] for [productId], returning once the host has
     * accepted it. Its amount is a decimal string of CASH units.
     */
    @Throws(HostPaymentTopUpException::class)
    suspend fun topUp(productId: ProductId, request: HostPaymentTopUpRequest)

    /**
     * Follow [productId]'s top-up [id] on the engine, pushing each status it
     * reports with [TrUAPIHostRuntime.notifyTopUpStatus], and return when the
     * engine's stream ends. Throw `TopUpNotFound` when the engine holds no such
     * top-up. The core cancels the call once it has a final status.
     */
    @Throws(HostPaymentTopUpStatusSubscribeException::class)
    suspend fun followTopUp(productId: ProductId, id: ByteArray)
}

/**
 * Native payment engine, which pays from the user's balance to an account.
 * Install with [TrUAPIHostRuntime.setPayments], once. A runtime without one
 * answers payment requests with `Unsupported`.
 *
 * The core hashes the product into every id it passes. Answer
 * `InsufficientBalance` whenever the balance is short: the core turns it into
 * `Rejected` for a product without balance access. The core asks to follow a
 * payment with [followPayment]; push what the engine reports with
 * [TrUAPIHostRuntime.notifyPaymentStatus].
 */
interface PaymentHostBridge {
    /**
     * Ask the user to approve payment [request] for [productId], returning once
     * they have decided and the host took it on. Its amount is a decimal string
     * of CASH units.
     */
    @Throws(HostPaymentException::class)
    suspend fun requestPayment(productId: ProductId, request: HostPaymentRequest)

    /**
     * Follow [productId]'s payment [id] on the engine, pushing each status it
     * reports with [TrUAPIHostRuntime.notifyPaymentStatus], and return when the
     * engine's stream ends. Throw `PaymentNotFound` when the engine holds no
     * such payment. The core cancels the call once it has a final status.
     */
    @Throws(HostPaymentStatusSubscribeException::class)
    suspend fun followPayment(productId: ProductId, id: ByteArray)
}

/**
 * Native balance view, which shares what a payment can spend with a product.
 * Install with [TrUAPIHostRuntime.setBalance], once. The core owns balance
 * access, so do not prompt for it here.
 */
interface BalanceHostBridge {
    /**
     * Follow the user's spendable balance, pushing the current one and each
     * change with [TrUAPIHostRuntime.notifyBalance], and return when the
     * stream ends. The core cancels the call once no product follows the
     * balance, and calls again when one does.
     */
    @Throws(HostRejection::class)
    suspend fun followBalance()
}

private class TopUpCallbackAdapter(private val bridge: TopUpHostBridge) : NativeTopUpCallbacks {
    override suspend fun topUp(productId: ProductId, request: HostPaymentTopUpRequest) =
        try {
            bridge.topUp(productId, request)
        } catch (error: HostPaymentTopUpException) {
            throw error
        } catch (cancellation: CancellationException) {
            throw cancellation
        } catch (error: Throwable) {
            throw HostPaymentTopUpException.Unknown(hostRejectionReason(error)).apply { initCause(error) }
        }

    override suspend fun followTopUp(productId: ProductId, id: ByteArray) =
        try {
            bridge.followTopUp(productId, id)
        } catch (error: HostPaymentTopUpStatusSubscribeException) {
            throw error
        } catch (cancellation: CancellationException) {
            throw cancellation
        } catch (error: Throwable) {
            throw HostPaymentTopUpStatusSubscribeException.Unknown(hostRejectionReason(error))
                .apply { initCause(error) }
        }
}

private class PaymentCallbackAdapter(private val bridge: PaymentHostBridge) : NativePaymentCallbacks {
    override suspend fun requestPayment(productId: ProductId, request: HostPaymentRequest) =
        try {
            bridge.requestPayment(productId, request)
        } catch (error: HostPaymentException) {
            throw error
        } catch (cancellation: CancellationException) {
            throw cancellation
        } catch (error: Throwable) {
            throw HostPaymentException.Unknown(hostRejectionReason(error)).apply { initCause(error) }
        }

    override suspend fun followPayment(productId: ProductId, id: ByteArray) =
        try {
            bridge.followPayment(productId, id)
        } catch (error: HostPaymentStatusSubscribeException) {
            throw error
        } catch (cancellation: CancellationException) {
            throw cancellation
        } catch (error: Throwable) {
            throw HostPaymentStatusSubscribeException.Unknown(hostRejectionReason(error))
                .apply { initCause(error) }
        }
}

private class BalanceCallbackAdapter(private val bridge: BalanceHostBridge) : NativeBalanceCallbacks {
    override suspend fun followBalance() = withHostRejection { bridge.followBalance() }
}

/**
 * Bootstrap helper for the native localhost WebSocket bridge that a product
 * execution starts.
 */
object LocalhostBridgeBootstrap {
    /**
     * Supplies the WebSocket endpoint to the shared browser container.
     * Inject at document start, before the container and product scripts.
     */
    fun script(port: UShort, token: String): String =
        localhostBridgeBootstrapScript(port = port, token = token)
}

/**
 * Process-owned Rust host runtime. Product executables open independent
 * connections from this object and share its authentication and core services.
 * It reads [remoteConfig] from launch and opens the core database in [HostRuntimeConfig.databaseDirectory].
 * [workerEngine] runs the products' workers. A host that runs them in WebViews passes its WebView host.
 */
class TrUAPIHostRuntime @Throws(NativeRuntimeConfigException::class) constructor(
    bridge: HostBridge,
    runtimeConfig: HostRuntimeConfig,
    remoteConfig: CoreRemoteConfigStore,
    workerEngine: WorkerEngine,
    nativeWallet: NativeCoinageHost? = null,
) : AutoCloseable {
    // Co-owns the adapter alongside the generated FfiConverter handle map,
    // which is what actually keeps the callback object alive for the runtime.
    private val storageGroup = Any()
    private val callbackRetainer: HostCallbacks = HostCallbackAdapter(bridge, storageGroup)
    private val nativeWalletRetainer: NativeCoinageCallbacks? =
        nativeWallet?.let(::NativeCoinageCallbackAdapter)
    private val closed = AtomicBoolean(false)
    private val inner = NativeTrUApiHostRuntime.withRuntimeConfig(
        callbackRetainer,
        runtimeConfig,
        remoteConfig,
        nativeWalletRetainer,
        workerEngine.withStorageGroup(storageGroup),
    )

    // Co-owns the contacts adapter for as long as the runtime holds it.
    private var contactsRetainer: NativeContactsCallbacks? = null

    /** Persisted product permissions, including grants created before this process started. */
    @Throws(HostRejection::class)
    suspend fun permissionAuthorizations(productId: ProductId): List<PermissionAuthorizationEntry> =
        inner.permissionAuthorizations(productId)

    @Throws(HostRejection::class)
    suspend fun permissionAuthorizationStatus(
        productId: ProductId,
        request: PermissionAuthorizationRequest,
    ): PermissionAuthorizationStatus = inner.permissionAuthorizationStatus(productId, request)

    @Throws(HostRejection::class)
    suspend fun permissionAuthorizationStatuses(
        productId: ProductId,
        requests: List<PermissionAuthorizationRequest>,
    ): List<PermissionAuthorizationStatus> = inner.permissionAuthorizationStatuses(productId, requests)

    /** Settings edits go through the process authority, not a live product execution. */
    @Throws(HostRejection::class)
    suspend fun setPermissionAuthorizationStatus(
        productId: ProductId,
        request: PermissionAuthorizationRequest,
        status: PermissionAuthorizationStatus,
    ) = inner.setPermissionAuthorizationStatus(productId, request, status)

    /** Import missing legacy decisions only. Existing canonical decisions always win. */
    @Throws(HostRejection::class)
    suspend fun importPermissionAuthorizations(
        productId: ProductId,
        entries: List<PermissionAuthorizationEntry>,
    ): List<PermissionAuthorizationEntry> = inner.importPermissionAuthorizations(productId, entries)

    @Throws(HostRejection::class)
    suspend fun permissionAuthorizationProducts(): List<String> = inner.permissionAuthorizationProducts()

    @Throws(HostRejection::class)
    fun permissionAuthorizationRevision(productId: ProductId): ULong =
        inner.permissionAuthorizationRevision(productId)

    @Throws(HostRejection::class)
    suspend fun setPermissionAuthorizationStatusIfCurrent(
        productId: ProductId,
        request: PermissionAuthorizationRequest,
        status: PermissionAuthorizationStatus,
        revision: ULong,
    ): Boolean = inner.setPermissionAuthorizationStatusIfCurrent(productId, request, status, revision)

    /**
     * Install the host's contacts adapter, which owns the contact list and
     * draws the picker.
     *
     * Set-once, so the picker cannot change hands under a running product.
     * Returns whether this call installed it. Call it before opening any
     * product execution.
     */
    fun setContacts(contacts: ContactsHostBridge): Boolean {
        val adapter = ContactsCallbackAdapter(contacts)
        contactsRetainer = adapter
        return inner.setContactsCallbacks(adapter)
    }

    /** Invalidate previously resolved handles and placements when a contact changes. */
    fun notifyContactsChanged() {
        inner.notifyContactsChanged()
    }

    // Co-owns the scanner adapter for as long as the runtime holds it.
    private var scannerRetainer: NativeScannerCallbacks? = null

    /**
     * Install the host's scanner before opening any product execution.
     * Set-once: returns whether this call installed it.
     */
    fun setScanner(scanner: ScannerHostBridge): Boolean {
        val adapter = ScannerCallbackAdapter(scanner)
        scannerRetainer = adapter
        return inner.setScannerCallbacks(adapter)
    }

    // Co-owns the funding adapter for as long as the runtime holds it.
    private var fundingRetainer: NativeFundingCallbacks? = null

    /**
     * Install the host's funding overlay. Set-once; returns whether this call
     * installed it. Call it before opening any product execution.
     */
    fun setFunding(funding: FundingHostBridge): Boolean {
        val adapter = FundingCallbackAdapter(funding)
        fundingRetainer = adapter
        return inner.setFundingCallbacks(adapter)
    }

    /**
     * Open a funding session on the host's own behalf and show the overlay.
     * Returns the session id, or `null` when the user dismissed it.
     */
    @Throws(HostRejection::class)
    suspend fun openFunding(direction: FundingDirection, amount: U128? = null): String? =
        inner.openFunding(direction, amount)

    /** Whether the host offers any funding provider; [FundingChangeKind.PROVIDERS] says when it may have changed. */
    fun fundingAvailable(): Boolean = inner.fundingAvailable()

    /**
     * Cancel session [intent] at the user's request, and say what that did. Once money has moved, a cancel is a request
     * its provider answers with a refusal or an offer, which arrives on the session's `cancel`, read through
     * [fundingSession] once [FundingHostBridge.fundingChanged] says it changed. [CancelOutcome.TOO_LATE] means the
     * balance was already credited.
     */
    @Throws(HostRejection::class)
    suspend fun cancelFunding(intent: String): CancelOutcome = inner.cancelFunding(intent)

    /**
     * Answer the provider's cancel offer on session [intent]: the [terms] the host showed to accept them, `null` to
     * decline. Terms other than the open offer's answer `NO_OFFER`.
     */
    @Throws(HostRejection::class)
    suspend fun confirmFundingCancel(intent: String, terms: CancelTerms?): CancelConfirmation =
        inner.confirmFundingCancel(intent, terms)

    /** Every ended funding session, as summaries newest first. Read it whenever the host shows history. */
    fun fundingHistory(): List<FundingSessionSummary> = inner.fundingHistory()

    /** Ended funding session [intent]'s summary, including a cancel that moved no money, which [fundingHistory] leaves out. */
    fun fundingSummary(intent: String): FundingSessionSummary? = inner.fundingSummary(intent)

    /** Whether funding session [intent] is still open, so its overlay can be shown again. */
    fun fundingSessionOpen(intent: String): Boolean = inner.fundingSessionOpen(intent)

    /** Record that the host told the user how ended session [intent] went. */
    @Throws(HostRejection::class)
    suspend fun acknowledgeFundingSession(intent: String): Boolean = inner.acknowledgeFundingSession(intent)

    /** Funding session [intent] as the core holds it in full; `null` once only its summary is kept. */
    fun fundingSession(intent: String): FundingSession? = inner.fundingSession(intent)

    /** Funding session [intent]'s progress now, while the core holds it in full. */
    fun fundingProgress(intent: String): FundingProgress? = inner.fundingProgress(intent)

    /** What funding session [intent]'s overlay offers, while it is up. */
    fun fundingOptions(intent: String): FundingOptions? = inner.fundingOptions(intent)

    /**
     * Why [amount] cannot go ahead in session [intent], if it cannot: more than [spendable] on a withdrawal, then
     * what every provider's refusal of this amount said, then the amount limits its options show.
     */
    fun fundingAmountIssue(intent: String, amount: U128, spendable: U128?): FundingAmountIssue? =
        inner.fundingAmountIssue(intent, amount, spendable)

    /** Funding session [intent]'s latest quote list, while its overlay is up. */
    fun fundingQuotes(intent: String): FundingQuoteList? = inner.fundingQuotes(intent)

    /** Every funding session the core holds in full, with its progress now, newest opened first. */
    fun fundingEntries(): List<FundingBookEntry> = inner.fundingEntries()

    /**
     * Offer the providers Remote Config lists by their published names, without a TLD. Call it on every configuration refresh: a call listing what
     * the last one listed changes nothing.
     */
    @Throws(HostRejection::class)
    fun setFundingProviderConfig(publishedNames: List<String>) {
        inner.setFundingProviderConfig(publishedNames)
    }

    /**
     * Show the screen session [intent]'s provider asked for through [FundingHostBridge.providerFrameRequested].
     * Answers whether one was waiting.
     */
    fun openProviderFrame(intent: String): Boolean = inner.openProviderFrame(intent)

    /** Whether session [intent]'s provider waits for its screen to be opened, to show the notice again after a redraw. */
    fun fundingFrameWaiting(intent: String): Boolean = inner.fundingFrameWaiting(intent)

    /**
     * Ask every provider routing the selected rail to price [amount] for session [intent], on what
     * [selectFundingOptions] last reported. The list is read through [fundingQuotes] once
     * [FundingHostBridge.fundingChanged] says it changed, and is asked for again every minute until the session is
     * handed to a provider, ends or leaves the overlay, or another amount or selection is asked; asking what the
     * running request prices keeps it. Returns the request id the list carries, `null` while the selection names no
     * asset or [amount] is zero.
     */
    fun getFundingQuote(intent: String, amount: U128): ULong? = inner.getFundingQuote(intent, amount)

    /**
     * Start session [intent] on the best quote of request [requestId] once every provider answered it, at once when
     * they already have. A new quote request, selection, [cancelFundingAutoStart] or a list with no usable quote
     * disarms it.
     */
    fun startFundingWhenQuoted(intent: String, requestId: ULong) {
        inner.startFundingWhenQuoted(intent, requestId)
    }

    /** Disarm [startFundingWhenQuoted] for session [intent], as the user leaves its quotes. */
    fun cancelFundingAutoStart(intent: String) {
        inner.cancelFundingAutoStart(intent)
    }

    /**
     * Report what the user picked so far in session [intent]'s overlay, whenever it changes. The countries and
     * amount limits it leads to are read through [fundingOptions] once [FundingHostBridge.fundingChanged] says they
     * changed. Ignored once the overlay has closed.
     */
    fun selectFundingOptions(intent: String, selection: FundingSelection) {
        inner.selectFundingOptions(intent, selection)
    }

    /** Hand session [intent] to provider [providerId], on the quote [quoteId] the user chose it by. */
    @Throws(HostRejection::class)
    suspend fun selectFundingProvider(intent: String, providerId: ProductId, quoteId: String): Boolean =
        inner.selectFundingProvider(intent, providerId, quoteId)

    // Co-own the payment adapters for as long as the runtime holds them.
    private var topUpRetainer: NativeTopUpCallbacks? = null
    private var paymentRetainer: NativePaymentCallbacks? = null
    private var balanceRetainer: NativeBalanceCallbacks? = null

    /**
     * Install the host's top-up engine. Set-once; returns whether this call
     * installed it. Call it before opening any product execution.
     */
    fun setTopUp(topUp: TopUpHostBridge): Boolean {
        val adapter = TopUpCallbackAdapter(topUp)
        topUpRetainer = adapter
        return inner.setTopUpCallbacks(adapter)
    }

    /** Report a later status of [productId]'s top-up [id] to the products following it. */
    fun notifyTopUpStatus(productId: ProductId, id: ByteArray, status: HostPaymentTopUpStatusSubscribeItem) {
        inner.notifyTopUpStatus(productId, id, status)
    }

    /**
     * Install the host's payment engine. Set-once; returns whether this call
     * installed it. Call it before opening any product execution.
     */
    fun setPayments(payments: PaymentHostBridge): Boolean {
        val adapter = PaymentCallbackAdapter(payments)
        paymentRetainer = adapter
        return inner.setPaymentCallbacks(adapter)
    }

    /** Report a later status of [productId]'s payment [id] to the products following it. */
    fun notifyPaymentStatus(productId: ProductId, id: ByteArray, status: HostPaymentStatusSubscribeItem) {
        inner.notifyPaymentStatus(productId, id, status)
    }

    /**
     * Install the host's balance view. Set-once; returns whether this call
     * installed it. Call it before opening any product execution.
     */
    fun setBalance(balance: BalanceHostBridge): Boolean {
        val adapter = BalanceCallbackAdapter(balance)
        balanceRetainer = adapter
        return inner.setBalanceCallbacks(adapter)
    }

    /**
     * Push the user's spendable balance, a decimal string of CASH units, while
     * the core follows it through [BalanceHostBridge.followBalance].
     */
    fun notifyBalance(available: String) {
        inner.notifyBalance(available)
    }

    /**
     * Open an app connection for [productId].
     * Pass [chat] to install the host's Chat adapter; hosts without the Chat
     * modality omit it. Pass [game] to hold game reminders, and omit it where
     * the host cannot. Pass [media] only for a complete trusted capture/RTC/compositor
     * backend. Its generated typed callbacks are host-only and retained until
     * execution close. The worker engine opens its execution on the issuing host.
     */
    fun openAppExecution(
        bridge: HostBridge,
        productId: ProductId,
        chat: ChatHostBridge? = null,
        game: GameHostBridge? = null,
        media: NativeMediaCallbacks? = null,
    ): TrUAPIProductExecution = openExecutionWithBridges(bridge, productId, storageGroup, chat, game, media) { callbacks ->
        inner.openAppExecution(productId, callbacks)
    }

    /** Open a widget connection for [productId], with the same adapters as [openAppExecution]. */
    fun openWidgetExecution(
        bridge: HostBridge,
        productId: ProductId,
        chat: ChatHostBridge? = null,
        game: GameHostBridge? = null,
        media: NativeMediaCallbacks? = null,
    ): TrUAPIProductExecution = openExecutionWithBridges(bridge, productId, storageGroup, chat, game, media) { callbacks ->
        inner.openWidgetExecution(productId, callbacks)
    }

    /** Report the current state and every subsequent change until shutdown. */
    fun workerExecutionState(productId: ProductId): Flow<WorkerState> =
        workerStates { observer ->
            workerCall(onClosed = { null }) { inner.observeWorkerExecution(productId, observer) }
        }

    private inline fun <T> workerCall(
        onClosed: () -> T = { error("TrUAPIHostRuntime is closed") },
        call: () -> T,
    ): T {
        if (closed.get()) return onClosed()
        return try {
            call()
        } catch (failure: IllegalStateException) {
            // UniFFI keeps the handle alive during a call, but close can win before entry.
            if (!inner.uniffiIsDestroyed) throw failure
            onClosed()
        }
    }

    /** The first claim requests a start. Returns null for a product outside the host's stack. */
    fun claimWorker(productId: ProductId): WorkerClaim? =
        workerCall { inner.claimWorker(productId) }?.let(::WorkerClaim)

    /** Resolve a worker's tree and report material failures to the execution that drew it. */
    fun resolveWorkerMaterials(
        execution: WorkerExecution,
        tree: RendererNode,
        context: RenderContext,
        floatFilterable: Boolean,
    ): MaterialsResolution = MaterialsResolution { observer ->
        workerCall { inner.resolveWorkerMaterials(execution, tree, context, floatFilterable, observer) }
    }

    /** All durable registrations; inspect syncPending before synchronizing. */
    suspend fun receivingPending(): List<ReceivingRegistration> = inner.receivingPending()

    suspend fun receivingSynchronized(productId: String, revision: ULong): Boolean =
        inner.receivingSynchronized(productId, revision)

    suspend fun receivingIngest(
        productId: String, revision: ULong, watchId: String,
        actualGenesis: String, actualChannel: String, actualTopics: List<String>, frame: ByteArray,
    ): List<ReceivingEvent> = inner.receivingIngest(productId, revision, watchId, actualGenesis, actualChannel, actualTopics, frame)

    suspend fun receivingIngestStatement(
        productId: String, revision: ULong, watchId: String,
        actualGenesis: String, statement: ByteArray,
    ): List<ReceivingEvent> = inner.receivingIngestStatement(productId, revision, watchId, actualGenesis, statement)

    /** Reserve display only after rechecking current authority and receipts. */
    suspend fun receivingPrepareDisplay(productId: String, revision: ULong, eventId: String): ReceivingEvent? =
        inner.receivingPrepareDisplay(productId, revision, eventId)

    /** Read-only authorization before opening a verified product, with sequence zero. */
    suspend fun receivingValidateActivation(productId: String, revision: ULong, eventId: String): ReceivingEvent? =
        inner.receivingValidateActivation(productId, revision, eventId)

    suspend fun receivingConfirmDisplay(productId: String, revision: ULong, eventId: String) =
        inner.receivingConfirmDisplay(productId, revision, eventId)

    /** Clear only an explicitly failed display; an unknown outcome remains pending. */
    suspend fun receivingCancelDisplay(productId: String, revision: ULong, eventId: String) =
        inner.receivingCancelDisplay(productId, revision, eventId)

    suspend fun receivingActivate(productId: String, revision: ULong, eventId: String): ReceivingEvent? =
        inner.receivingActivate(productId, revision, eventId)

    suspend fun receivingRevoke(productId: String) = inner.receivingRevoke(productId)

    suspend fun receivingMarkTransportChanged(productId: String) = inner.receivingMarkTransportChanged(productId)

    /**
     * Deliver a press inside a body the product's worker drew. Throws
     * [ProductRuntimeException.NotConnected] while the worker is not running.
     */
    fun publishWorkerRendererAction(productId: ProductId, action: HostRendererActionSubscribeItem) =
        workerCall { inner.publishWorkerRendererAction(productId, action) }

    /** Replace a claimed worker while keeping its claims active. */
    fun reloadWorker(productId: ProductId) = workerCall { inner.reloadWorker(productId) }

    /**
     * Forget one product: revoke its grants and Allow once answers, then
     * remove its values from product storage through
     * [HostBridge.clearProductStorage] on the bridge this runtime was built
     * with. The wallet session and other products are kept. Stop the product's
     * executions first: a value a running execution writes after the clear is
     * kept.
     */
    suspend fun clearProductState(productId: ProductId) {
        inner.clearProductState(productId)
    }

    /**
     * Tell the pairing host behind [deeplink] that allowance allocation is
     * under way, so it leaves its QR screen while the allocation runs.
     *
     * Answering needs this host's own statement-store allowance, so register
     * the `WalletSso` renewal target first. The peer's own device statement
     * account is the other target, read with `parsePairingDeeplink` and
     * tracked before [establishPairing] runs; the allocation this notice
     * covers is what that call waits on. The returned handle is owed a
     * [notifyPairingFailed] if pairing then fails: the peer has dropped its QR
     * and waits without a deadline of its own.
     *
     * The handle holds the responder statement secret the notice was signed
     * with, and nothing consumes it, so `destroy()` it once the pairing
     * settles — on the succeeding path as well as the failing one. Wrapping
     * the whole pairing in `use { }` covers both.
     */
    suspend fun notifyPairingAllowanceAllocation(deeplink: String): NativeAnnouncedPairing =
        inner.notifyPairingAllowanceAllocation(deeplink)

    /**
     * Tell a pairing host that already dropped its QR why pairing stopped.
     *
     * Takes the handle from [notifyPairingAllowanceAllocation], so the notice
     * is signed by the account that already reached that peer even if this
     * host's signer has rotated since.
     */
    suspend fun notifyPairingFailed(announced: NativeAnnouncedPairing, reason: String) {
        inner.notifyPairingFailed(announced, reason)
    }

    /**
     * Answer a pairing host's handshake deeplink, without serving the session
     * it opens.
     *
     * The answer is signed by this host's own SSO statement identity, so the
     * `WalletSso` renewal target has to be allocated for it to reach the
     * Statement Store at all. The peer's device statement account is the other
     * tracked target, since this host allocates the allowance the peer authors
     * its own session statements under; read it from the deeplink with
     * `parsePairingDeeplink`. A pairing that fails after that leaves the peer's
     * target to untrack again, unless the device was already paired and the
     * target still carries a live pairing.
     *
     * A device that pairs here reaches [HostBridge.devicePaired]. Serving the
     * session is [resumePairing], called with the peer this host persisted.
     */
    suspend fun establishPairing(deeplink: String) {
        inner.establishPairing(deeplink)
    }

    /**
     * Serve a paired host's SSO session until it ends.
     *
     * Runs for the life of the session, so give it its own coroutine. Only
     * [ResponderExit.PEER_DISCONNECTED] authorises dropping the stored
     * pairing; after [ResponderExit.SUBSCRIPTION_ENDED] or a thrown error the
     * peer is still paired and this can be called again.
     */
    suspend fun resumePairing(peer: PairedSsoPeer): ResponderExit = inner.resumePairing(peer)

    /**
     * Tell a paired host this signing host is ending their SSO session.
     *
     * Submits the disconnect notice and nothing else. The local side is the
     * caller's: cancel that peer's [resumePairing] coroutine, which otherwise
     * keeps answering a host this one no longer considers paired, and untrack
     * its device statement account, which otherwise keeps being renewed every
     * period. Dropping the stored pairing alone leaves both running.
     */
    suspend fun disconnectPairedHost(peer: PairedSsoPeer) {
        inner.disconnectPairedHost(peer)
    }

    /**
     * Bind one paired host to the active wallet, for a host that owns the SSO
     * transport itself.
     *
     * The two keys are the ones the transport answers that peer with. The
     * call is rejected unless they are the active wallet's own, so a service
     * can only answer for the wallet its peer paired with.
     */
    @Throws(HostRejection::class)
    fun openSsoService(
        ownStatementAccountId: ByteArray,
        ownEncryptionPublicKey: ByteArray,
    ): SsoAccountHolderService = inner.openSsoService(ownStatementAccountId, ownEncryptionPublicKey)

    /**
     * Build the SCALE-encoded `Disconnected` message to post over a session
     * the wallet is ending. Posting it and dropping the stored pairing stay
     * with the caller.
     */
    fun prepareDisconnectRequest(): ByteArray = inner.prepareDisconnectRequest()

    /** Core-owned logout for the process-wide authentication session. */
    fun disconnect() {
        inner.disconnect()
    }

    /**
     * Read the core data that [key] names, for the phone that replaces this
     * one. Throws unless this phone reported [InstallationStatus.HandingOver].
     *
     * The app may split the batch into several messages. Each purse must
     * arrive before or together with its cheques.
     */
    @Throws(HostRejection::class)
    suspend fun exportDeviceTransferData(key: CoreDeviceTransferEntityKey): CoreDeviceTransferBatch =
        inner.exportDeviceTransferData(key)

    /**
     * Store core data that the phone this one replaces sent, and return once
     * it is saved. Storing the same batch again changes nothing. Throws while
     * this phone is active or handing over, and when no user is signed in.
     */
    @Throws(HostRejection::class)
    suspend fun applyDeviceTransferData(batch: CoreDeviceTransferBatch) = inner.applyDeviceTransferData(batch)

    /**
     * How many NFT moves are not final yet, including those not sent yet. A
     * device transfer does not carry them, so warn the user before it starts.
     */
    @Throws(HostRejection::class)
    suspend fun nftMovesInFlight(): UInt = inner.nftMovesInFlight()

    /** Report the core database's SQLite version, schema version and file path. */
    @Throws(NativeCoreDatabaseException::class)
    suspend fun coreDatabaseStatus(): DbStatus = inner.coreDatabaseStatus()

    /**
     * Profile metadata using [options] to force a lookup or suppress stale cached values.
     * Emits stored metadata when eligible, then a resolved value only when it differs or no
     * stored value was emitted. At most two values precede completion or a
     * [PublicProfileException]. Cancelling collection stops the core observation.
     */
    fun observePublicProfile(username: String, options: PublicProfileResolutionOptions): Flow<PublicProfile> =
        callbackFlow {
            val subscription = inner.observePublicProfile(
                username,
                options,
                object : NativePublicProfileObserver {
                    override fun onProfile(profile: PublicProfile) {
                        runCatching { trySend(profile) }
                    }

                    override fun onComplete() {
                        runCatching { close() }
                    }

                    override fun onError(error: PublicProfileException) {
                        runCatching { close(error) }
                    }
                },
            )
            awaitClose {
                subscription.cancel()
                subscription.close()
            }
        }.buffer(2)

    /**
     * The image [reference] names, read from Bulletin by the core and checked against its CID and
     * the image policy. Key a disk cache on [LoadedImage.contentKey]. Cancelling the coroutine
     * stops the load.
     */
    @Throws(ImageException::class)
    suspend fun loadImage(reference: ImageReference): LoadedImage = inner.loadImage(reference)

    /**
     * The materials of [tree], a saved face or a preview, in [context]: for each
     * `Materials` node, whether it loads, draws its layers or draws plain.
     * Unless [floatFilterable], the shaders filter 32-bit float images
     * themselves. To resolve a new tree for the same body, start its resolution
     * before closing the old one.
     */
    fun resolveMaterials(tree: RendererNode, context: RenderContext, floatFilterable: Boolean): MaterialsResolution =
        MaterialsResolution { observer -> inner.resolveMaterials(tree, context, floatFilterable, observer) }

    /**
     * The Pocket collection, pinned cards first, now and after every change. A
     * read that fails ends the flow with [HostRejection]; collect it again to
     * retry.
     */
    fun pocketCards(): Flow<List<PocketEntry>> =
        observedFlow {
            inner.observePocketCards(
                object : NativePocketObserver {
                    // Declared infallible by the core, so a throw here would abort the process.
                    override fun onCards(cards: List<PocketEntry>) {
                        runCatching { trySend(cards) }
                    }

                    override fun onError(reason: String) {
                        runCatching { close(HostRejection.Rejected(reason)) }
                    }
                },
            )
        }

    /**
     * Add a card the user approved, with the face they approved it by. An id
     * or title a product could not use is refused with [PocketAddException].
     */
    @Throws(PocketAddException::class)
    suspend fun addPocketCard(productId: ProductId, cardId: String, title: String, face: RendererNode) =
        inner.addPocketCard(productId, cardId, title, face)

    /** Remove a card on the user's behalf, unless it is pinned. */
    @Throws(NativeCoreDatabaseException::class)
    suspend fun removePocketCard(productId: ProductId, cardId: String): PocketCardRemoval =
        inner.removePocketCard(productId, cardId)

    /** The newest face kept for one side of a card, if one is. */
    @Throws(NativeCoreDatabaseException::class)
    suspend fun pocketCardFace(
        productId: ProductId,
        cardId: String,
        side: PocketCardSide = PocketCardSide.FRONT,
    ): RendererNode? = inner.pocketCardFace(productId, cardId, side)

    /**
     * Decide durable transactions from the chain until none is live, then
     * return. Await it from the background task [HostBridge.durableWorkChanged]
     * asks for; a throw means recovery stopped early and the task should be
     * retried. Cancelling the coroutine stops it.
     */
    @Throws(RecoveryException::class)
    suspend fun runDurableRecovery() = inner.runDurableRecovery()

    /**
     * Report whether this phone is the user's active installation. Call it
     * each time the status differs from the last one reported, starting from
     * `HostRuntimeConfig.installationStatus`.
     *
     * NFT purses work only while this phone is active. When it becomes active
     * again, the core scans the user's other installations again.
     */
    fun notifyInstallationStatusChanged(status: InstallationStatus) =
        inner.notifyInstallationStatusChanged(status)

    /** Activate or replace the process-wide local signing session. */
    @Throws(HostRejection::class)
    fun activateLocalSession(secret: ByteArray, liteUsername: String? = null) {
        inner.activateLocalSession(secret, liteUsername)
    }

    /** This device's 32-byte X25519 encryption secret, the key behind `SessionUiInfo.deviceEncPublicKey`. */
    @Throws(HostRejection::class)
    fun deviceEncryptionKey(): ByteArray = inner.deviceEncryptionKey()

    @Throws(HostRejection::class)
    fun replaceDeviceEncryptionKey(secret: ByteArray) {
        inner.replaceDeviceEncryptionKey(secret)
    }

    /** Push a JSON-RPC response from a native chain connection into the runtime. */
    fun notifyChainResponse(connectionId: UInt, json: String) {
        inner.notifyChainResponse(connectionId, json)
    }

    /** Notify the runtime that a native chain connection closed externally. */
    fun notifyChainClosed(connectionId: UInt) {
        inner.notifyChainClosed(connectionId)
    }

    /**
     * Record the accounts renewal should keep allowed on the Statement Store.
     * Needs an active session, so call it after [activateLocalSession] or after
     * pairing, not at construction.
     *
     * Recipe-shaped targets survive a change of root entropy; a raw
     * [StatementRenewalTarget.Account] does not, so re-track those
     * whenever the active identity changes.
     */
    @Throws(HostRejection::class)
    fun trackStatementRenewalTargets(targets: List<StatementRenewalTarget>) {
        inner.trackStatementRenewalTargets(targets)
    }

    /**
     * The accounts the ledger tracks, in the order they were tracked. Needs no
     * active session, so a worker can read it on a cold start before deciding
     * whether a pass is worth running.
     */
    @Throws(HostRejection::class)
    fun statementRenewalTargets(): List<TrackedStatementRenewalTarget> =
        inner.statementRenewalTargets()

    /**
     * The root public key the active identity records its fixed entries under.
     * An entry from [statementRenewalTargets] whose owner is this key, or which
     * has no owner, is one a pass will renew; any other is one it will prune.
     */
    @Throws(HostRejection::class)
    fun statementRenewalOwnerKey(): ByteArray = inner.statementRenewalOwnerKey()

    /**
     * Stop renewing one fixed statement account, reporting whether the ledger
     * held it. Scoped to the active identity, so it never removes an entry
     * another identity promised.
     */
    @Throws(HostRejection::class)
    fun untrackStatementRenewalAccount(accountId: ByteArray): Boolean =
        inner.untrackStatementRenewalAccount(accountId)

    /**
     * Run one renewal pass now, reporting what each tracked target got. Submits
     * extrinsics and blocks until they are included, so call it from a
     * WorkManager worker rather than the main thread.
     */
    @Throws(HostRejection::class)
    fun renewStatementAllowances(): StatementRenewalReport = inner.renewStatementAllowances()

    /**
     * Start the in-process renewal loop, for a host that stays resident. A
     * suspended app stops ticking, so prefer scheduling
     * [renewStatementAllowances].
     */
    fun startStatementAllowanceRenewal() {
        inner.startStatementAllowanceRenewal()
    }

    /**
     * The in-process loop's own cadence, capped at an hour. A host scheduling
     * one wake-up per period should read a value under an hour as the boundary
     * approaching rather than waking hourly.
     */
    fun nextStatementRenewalDelay(): java.time.Duration = inner.nextStatementRenewalDelay()

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        try {
            inner.shutdownProductWorkers()
        } finally {
            inner.close()
        }
    }
}

internal fun workerStates(subscribe: (WorkerObserver) -> NativeSubscription?): Flow<WorkerState> =
    observedFlow(Channel.UNLIMITED) {
        subscribe(object : WorkerObserver {
            override fun changed(state: WorkerState) {
                runCatching { trySend(state) }
            }

            override fun finished() {
                runCatching { close() }
            }
        })
    }

private fun <T> observedFlow(
    capacity: Int = Channel.CONFLATED,
    subscribe: ProducerScope<T>.() -> NativeSubscription?,
): Flow<T> = callbackFlow {
    val subscription = subscribe()
    if (subscription == null) {
        close()
    } else {
        awaitClose {
            subscription.cancel()
            subscription.close()
        }
    }
}.buffer(capacity)

/**
 * The resolved materials of one tree, now and after each change, and the
 * reports the app makes against them. Close it to stop.
 */
class MaterialsResolution internal constructor(
    subscribe: (NativeMaterialsObserver) -> NativeMaterialsResolution,
) : AutoCloseable {
    private val latest = MutableStateFlow<ResolvedMaterials?>(null)
    private var closed = false

    /** The newest materials, `null` until the first. */
    val resolved: StateFlow<ResolvedMaterials?> = latest.asStateFlow()

    private val handle: NativeMaterialsResolution =
        subscribe(
            object : NativeMaterialsObserver {
                // Declared infallible by the core, so a throw here would abort the process.
                override fun onResolved(materials: ResolvedMaterials) {
                    runCatching { latest.value = materials }
                }
            },
        )

    /**
     * Draws node [node] plain for the rest of this resolution: its shader did not
     * compile ([MaterialFailure.UNSUPPORTED]), or an image argument could not
     * be used (`checkMaterialImage`'s reason, or [MaterialFailure.NOT_FOUND]).
     */
    @Synchronized
    fun report(node: UInt, material: ByteArray?, reason: MaterialFailure) {
        if (!closed) handle.report(node, material, reason)
    }

    @Synchronized
    override fun close() {
        if (closed) return
        closed = true
        handle.cancel()
        handle.close()
    }
}

/** A render the product declined or could not encode. */
class RendererStreamException(
    /** Why the product ended the render. */
    val reason: String,
) : Exception(reason)

internal fun openExecutionWithBridges(
    bridge: HostBridge,
    productId: ProductId,
    storageGroup: Any,
    chat: ChatHostBridge?,
    game: GameHostBridge?,
    media: NativeMediaCallbacks?,
    open: (ExecutionCallbacks) -> NativeProductExecution,
): TrUAPIProductExecution {
    val hostAdapter = HostCallbackAdapter(bridge, storageGroup)
    val chatAdapter = chat?.let(::ChatCallbackAdapter)
    val gameAdapter = game?.let(::GameCallbackAdapter)
    val execution = open(ExecutionCallbacks(hostAdapter, chatAdapter, gameAdapter, media))
    return TrUAPIProductExecution(execution, hostAdapter, chatAdapter, gameAdapter, media, storageGroup).also {
        CoreStorageAccess.register(it, bridge.coreStorage.storageIdentifier, storageGroup, productId)
    }
}

/** Stream redraws from this execution until the renderer finishes or collection ends. */
fun WorkerExecution.render(request: ProductRendererRenderRequest): Flow<RendererNode> =
    observedFlow {
        render(request, object : RendererObserver {
            override fun onUpdate(node: RendererNode) {
                runCatching { trySend(node) }
            }

            override fun onComplete() {
                runCatching { close() }
            }

            override fun onError(reason: String) {
                runCatching { close(RendererStreamException(reason)) }
            }
        })
    }

/**
 * One SPA or Chat executable connected to a shared [TrUAPIHostRuntime]. Closing
 * it shuts the connection down permanently; the runtime stays usable.
 */
class TrUAPIProductExecution internal constructor(
    private val inner: NativeProductExecution,
    private val callbackRetainer: HostCallbacks,
    private val chatRetainer: NativeChatCallbacks?,
    private val gameRetainer: NativeGameCallbacks?,
    private val mediaRetainer: NativeMediaCallbacks?,
    private val storageGroup: Any,
) : AutoCloseable {
    private val shutDown = AtomicBoolean(false)
    internal val isClosed: Boolean get() = shutDown.get()

    /**
     * Register this execution against the host runtime's shared localhost
     * bridge, minting an independent authentication token. Every execution
     * under the same host runtime connects through the same port.
     */
    @Throws(WsBridgeStartException::class)
    fun startWsBridge(bindPort: UShort = 0u): WsBridgeEndpoint = inner.startWsBridge(bindPort)

    /** Revoke this execution's bridge registration while leaving it reusable. */
    fun stopWsBridge() {
        inner.stopWsBridge()
    }

    /**
     * The materials of [tree], a body this execution's product rendered in
     * [context], as [TrUAPIHostRuntime.resolveMaterials]. A node that falls back is
     * also reported to the product.
     */
    fun resolveMaterials(tree: RendererNode, context: RenderContext, floatFilterable: Boolean): MaterialsResolution =
        MaterialsResolution { observer -> inner.resolveMaterials(tree, context, floatFilterable, observer) }

    /** Read the active session's X25519 chat identity private key, if any. */
    @Throws(HostRejection::class)
    fun sessionChatIdentityKey(): ByteArray? = inner.sessionChatIdentityKey()

    /**
     * Read a permission authorization status without prompting.
     *
     * A device capability resolves the OS gate as well as storage, so an OS
     * refusal reads as `Denied` whatever is stored. Remote, identity disclosure
     * and account access decisions have no OS gate.
     */
    @Throws(HostRejection::class)
    suspend fun permissionAuthorizationStatus(
        request: PermissionAuthorizationRequest,
    ): PermissionAuthorizationStatus = inner.permissionAuthorizationStatus(request)

    /** Authorize one native network operation, consuming an existing Allow once grant. */
    @Throws(HostRejection::class)
    suspend fun authorizeRemotePermission(request: RemotePermissionRequest): Boolean =
        inner.authorizeRemotePermission(request)

    /** Current core-derived Calling scope for trusted permission settings. */
    @Throws(HostRejection::class)
    suspend fun callingPermissionAuthorizationRequest(): PermissionAuthorizationRequest =
        inner.callingPermissionAuthorizationRequest()

    /** Re-read shared policy and fence this core's exact affected Media scope, without prompting. */
    @Throws(HostRejection::class)
    suspend fun refreshPermissionAuthorization(request: PermissionAuthorizationRequest) {
        inner.refreshPermissionAuthorization(request)
    }

    /**
     * Wait for already-enqueued cross-core permission refreshes from this runtime.
     * Call only after a policy setter returns, outside host lifecycle/storage locks.
     * A failed refresh has already fenced its affected core scope and is reported here.
     */
    @Throws(HostRejection::class)
    suspend fun awaitCoreStorageChanges() {
        CoreStorageAccess.awaitChanges(storageGroup)
    }

    /**
     * Authorize one device capability the web view gates itself, using the
     * product's saved, one-use, or prompted decision.
     */
    @Throws(HostRejection::class)
    suspend fun authorizeDevicePermission(request: HostDevicePermissionRequest): Boolean =
        inner.authorizeDevicePermission(request)

    /**
     * Update a stored permission authorization status. Passing `NotDetermined`
     * records a fresh Ask generation so the next product request prompts again.
     * UI callers may then await [awaitCoreStorageChanges] outside their own locks.
     */
    @Throws(HostRejection::class)
    fun setPermissionAuthorizationStatus(
        request: PermissionAuthorizationRequest,
        status: PermissionAuthorizationStatus,
    ) {
        inner.setPermissionAuthorizationStatus(request, status)
    }

    /** Push a host theme update to active TrUAPI theme subscriptions. */
    fun notifyThemeChanged(theme: HostThemeSubscribeItem) {
        inner.notifyThemeChanged(theme)
    }

    /** Push a host locale update to active TrUAPI locale subscriptions. */
    fun notifyLocaleChanged(locale: HostLocaleSubscribeItem) {
        inner.notifyLocaleChanged(locale)
    }

    /**
     * Push a host storage change to active TrUAPI storage subscriptions, across
     * every execution of the product; a null [value] means cleared.
     *
     * Only for changes the host makes itself. A write a product made through
     * TrUAPI already reaches its subscribers, so reporting one here delivers it
     * twice.
     */
    fun notifyStorageChanged(key: String, value: ByteArray?) {
        inner.notifyStorageChanged(key, value)
    }

    /** Push a preimage lookup update to active subscriptions for [key]. */
    fun notifyPreimageChanged(key: ByteArray, value: ByteArray?) {
        inner.notifyPreimageChanged(key, value)
    }

    /** Push a JSON-RPC response from a native chain connection into the core. */
    fun notifyChainResponse(connectionId: UInt, json: String) {
        inner.notifyChainResponse(connectionId, json)
    }

    /** Notify the core that a native chain connection closed externally. */
    fun notifyChainClosed(connectionId: UInt) {
        inner.notifyChainClosed(connectionId)
    }

    /** The process authority closes executions on revoke/reset, before notifying the shell. */
    fun isClosed(): Boolean = shutDown.get() || inner.isClosed()

    @Synchronized
    override fun close() {
        // `shutdown` goes through the generated call guard, which throws once
        // the handle is freed, so a repeat close must not reach it. Serialized
        // as well as guarded: a concurrent close could otherwise free the
        // handle between the guard and the call.
        if (shutDown.compareAndSet(false, true)) {
            CoreStorageAccess.unregister(this)
            inner.shutdown()
        }
        inner.close()
    }
}
