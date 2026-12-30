package io.paritytech.polkadotapp.feature_sso_api.domain

import io.novasama.substrate_sdk_android.extensions.toHexString
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.X25519PublicKey
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.domain.model.requireX25519PublicKey
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import kotlinx.coroutines.flow.Flow
import uniffi.truapi.DeviceSyncCheckpoint
import uniffi.truapi.PairHostOutcome
import uniffi.truapi.PairHostReview
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedHostChange
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingId
import uniffi.truapi.Unpaired
import kotlin.time.Instant

/** The hosts paired with the active wallet. The core pairs, serves and stores them. */
interface PairedHosts {
    /** The paired hosts, oldest first, read again whenever one is added or removed and when the wallet changes. */
    fun observe(): Flow<List<PairedHost>>

    /**
     * Pairs the host that shows the pairing code [deeplink]. The core reads the code, then calls [confirm] with
     * what the host says of itself, and pairs only on `true`. Fails with a `PairHostException`.
     */
    context(diagnostics: StalenessReportCollector)
    suspend fun pair(deeplink: String, confirm: suspend (PairHostReview) -> Boolean): Result<PairHostOutcome>

    /** Removes a paired host and tells it so. Fails with an `UnpairHostException`. */
    suspend fun unpair(peer: PairedSsoPeer): Result<Unpaired>

    /**
     * Answers what the paired hosts ask for while the flow is collected, and emits each host added or removed
     * meanwhile, those that serving removes included. Starts again after a failure.
     */
    fun serve(): Flow<PairedHostChange>

    /** Reads progress for this pairing. A device that pairs again starts with an empty checkpoint. */
    suspend fun deviceSyncCheckpoint(id: PairingId): Result<DeviceSyncCheckpoint>

    /** Records the last fully acknowledged window while this pairing is active. */
    suspend fun advanceDeviceSyncCheckpoint(id: PairingId, through: Instant): Result<Unit>

    /** Remembers the negotiated offer for reconnecting to this pairing. */
    suspend fun saveDeviceSyncOffer(id: PairingId, offerId: String): Result<Unit>
}

/** Names a device by its two public keys in navigation arguments and logs. */
val PairedHost.deviceId: String
    get() = peer.statementAccountId.toHexString() + peer.encryptionPublicKey.toHexString()

val PairedSsoPeer.accountId: AccountId
    get() = statementAccountId.intoAccountId()

val PairedSsoPeer.publicKey: X25519PublicKey
    get() = encryptionPublicKey.requireX25519PublicKey()
