package io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest

import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.flatRecover
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_chain_resources_api.domain.slotAllocator.NoFreeStmtStoreSlotsException
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.StatementStoreSlotAllocator
import io.paritytech.polkadotapp.feature_statement_store_api.domain.slotAllocator.totalCount
import uniffi.truapi.PairHostException
import uniffi.truapi.PairHostOutcome
import uniffi.truapi.PairHostReview
import uniffi.truapi.PairedSsoPeer
import javax.inject.Inject

class PairRequestInteractor @Inject constructor(
    private val pairedHosts: PairedHosts,
    private val slotAllocator: StatementStoreSlotAllocator,
) {
    context(diagnostics: StalenessReportCollector)
    suspend fun pair(deeplink: String, confirm: suspend (PairHostReview) -> Boolean): Result<PairHostOutcome> {
        var reviewed: PairedSsoPeer? = null

        return pairedHosts.pair(deeplink) { review ->
            reviewed = review.peer
            confirm(review)
        }.flatRecover { failure ->
            val peer = reviewed.takeIf { failure is PairHostException.NoFreeSlot }
                ?: return@flatRecover Result.failure(failure)

            slotAllocator.allocationsFor(peer.statementAccountId.intoAccountId())
                .flatMap { slots -> Result.failure(NoFreeStmtStoreSlotsException(slots.totalCount())) }
        }
    }
}
