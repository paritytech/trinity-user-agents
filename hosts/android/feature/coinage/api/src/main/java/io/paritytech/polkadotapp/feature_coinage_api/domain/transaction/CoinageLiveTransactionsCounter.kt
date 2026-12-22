package io.paritytech.polkadotapp.feature_coinage_api.domain.transaction

interface CoinageLiveTransactionsCounter {
    suspend fun countLiveTransactions(): Result<Int>
}
