package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapCancellableCatching
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker.reopenAfterFailure
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.truapi.PairHostOutcome
import uniffi.truapi.PairHostReview
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedHostChange
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.Unpaired
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class TrUAPIPairedHosts @Inject constructor(
    private val runtimeProvider: TrUAPIHostRuntimeProvider,
    private val pendingPairing: PendingHostPairing,
) : PairedHosts {
    private val serving = Mutex()

    override fun observe(): Flow<List<PairedHost>> = flow {
        val runtime = runtimeProvider.runtime().getOrThrow()
        // The core lists the hosts of the wallet its session is for, so a wallet switch changes the list too.
        val listChanged = merge(runtime.pairedHostChanges().map { }, runtimeProvider.walletSwitches.map { })

        emitAll(listChanged.map { runtime.pairedHosts() })
    }.reopenAfterFailure("Paired hosts")

    context(diagnostics: StalenessReportCollector)
    override suspend fun pair(
        deeplink: String,
        confirm: suspend (PairHostReview) -> Boolean,
    ): Result<PairHostOutcome> = runtimeProvider.runtime().mapCancellableCatching { runtime ->
        pendingPairing.during(PendingHostPairing.Pairing(confirm, diagnostics)) { runtime.pairHost(deeplink) }
    }.logFailure("Pairing failed")

    override suspend fun unpair(peer: PairedSsoPeer): Result<Unpaired> =
        runtimeProvider.runtime().mapCancellableCatching { it.unpairHost(peer) }

    override fun serve(): Flow<PairedHostChange> = flow {
        // The core serves once and stops when any caller does, so a caller waits for the one before it to stop.
        serving.withLock { emitAll(runtimeProvider.runtime().getOrThrow().servePairedHosts()) }
    }.reopenAfterFailure("Paired hosts are not served")
}
