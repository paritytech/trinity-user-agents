package io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment

interface ExternalPaymentsCounter {
    suspend fun countPendingPayments(): Result<Int>
}
