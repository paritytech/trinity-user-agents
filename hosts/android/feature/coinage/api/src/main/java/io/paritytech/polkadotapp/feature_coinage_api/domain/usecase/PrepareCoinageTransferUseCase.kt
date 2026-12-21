package io.paritytech.polkadotapp.feature_coinage_api.domain.usecase

import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.TransferMemo
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.TransferPlan
import io.paritytech.polkadotapp.feature_coinage_api.domain.transaction.model.CoinageHandoffCommit
import java.math.BigDecimal
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

interface PrepareCoinageTransferUseCase {
    suspend fun preparePlan(amount: BigDecimal): Result<TransferPlan>

    /**
     * Builds the memo without reserving the coins. Transactions are built in the background and retried
     * until [retryUntil] has passed with their inputs gone from the chain.
     *
     * [PreparedTransferMemo.handoffCommit] writes the reservation, already final, and registers those
     * transactions in one step, so it must run inside the database transaction that persists the memo: a crash
     * or a cancelled send then either loses all of it or keeps all of it.
     */
    @OptIn(ExperimentalTime::class)
    context(diagnostics: StalenessReportCollector)
    suspend fun prepareScheduledMemo(plan: TransferPlan, retryUntil: Instant): Result<PreparedTransferMemo>
}

data class PreparedTransferMemo(
    val memo: TransferMemo,
    val handoffCommit: CoinageHandoffCommit,
)

@OptIn(ExperimentalTime::class)
context(diagnostics: StalenessReportCollector)
suspend fun PrepareCoinageTransferUseCase.prepareScheduledMemo(amount: BigDecimal, retryUntil: Instant) =
    preparePlan(amount).flatMap { prepareScheduledMemo(it, retryUntil) }
