package io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest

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
import javax.inject.Inject

class PairRequestInteractor @Inject constructor(
    private val pairedHosts: PairedHosts,
    private val slotAllocator: StatementStoreSlotAllocator,
) {
    context(diagnostics: StalenessReportCollector)
    suspend fun pair(deeplink: String, confirm: suspend (PairHostReview) -> Boolean): Result<PairHostOutcome> =
        pairedHosts.pair(deeplink, confirm).flatRecover { failure ->
            if (failure !is PairHostException.NoFreeSlot) return@flatRecover Result.failure(failure)

            slotAllocator.allocations()
                .flatMap { slots -> Result.failure(NoFreeStmtStoreSlotsException(slots.totalCount())) }
        }
}
