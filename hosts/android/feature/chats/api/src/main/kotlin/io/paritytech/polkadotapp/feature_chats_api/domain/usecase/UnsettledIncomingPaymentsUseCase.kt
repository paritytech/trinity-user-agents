package io.paritytech.polkadotapp.feature_chats_api.domain.usecase

interface UnsettledIncomingPaymentsUseCase {
    suspend fun countUnsettledIncomingPayments(): Result<Int>
}
