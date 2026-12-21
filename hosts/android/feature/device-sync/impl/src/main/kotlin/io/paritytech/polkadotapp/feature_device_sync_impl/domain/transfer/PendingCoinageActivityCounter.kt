package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer

import io.paritytech.polkadotapp.common.utils.combineResults
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.UnsettledIncomingPaymentsUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.ExternalPaymentsCounter
import io.paritytech.polkadotapp.feature_coinage_api.domain.transaction.CoinageLiveTransactionsCounter
import io.paritytech.polkadotapp.feature_products_api.domain.operation.ProductOperationsCounter
import javax.inject.Inject

class PendingCoinageActivity(
    val unsettledIncomingPayments: Int,
    val liveTransactions: Int,
    val openProductOperations: Int,
    val pendingExternalPayments: Int,
) {
    val isEmpty: Boolean
        get() = unsettledIncomingPayments == 0 && liveTransactions == 0 && openProductOperations == 0 && pendingExternalPayments == 0
}

class PendingCoinageActivityCounter @Inject constructor(
    private val unsettledIncomingPaymentsUseCase: UnsettledIncomingPaymentsUseCase,
    private val coinageLiveTransactionsCounter: CoinageLiveTransactionsCounter,
    private val productOperationsCounter: ProductOperationsCounter,
    private val externalPaymentsCounter: ExternalPaymentsCounter,
) {
    suspend fun count(): Result<PendingCoinageActivity> = combineResults(
        unsettledIncomingPaymentsUseCase.countUnsettledIncomingPayments(),
        coinageLiveTransactionsCounter.countLiveTransactions(),
        productOperationsCounter.countOpenOperations(),
        externalPaymentsCounter.countPendingPayments(),
        ::PendingCoinageActivity,
    )
}
