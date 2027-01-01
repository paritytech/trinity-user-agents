package io.paritytech.polkadotapp.feature_chats_impl.domain.interactors

import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.isIncoming
import io.paritytech.polkadotapp.feature_chats_api.domain.usecase.UnsettledIncomingPaymentsUseCase
import io.paritytech.polkadotapp.feature_chats_impl.data.repository.ChatMessageRepository
import javax.inject.Inject
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage.Content.CoinagePayment.Status as PaymentStatus

class RealUnsettledIncomingPaymentsUseCase @Inject constructor(
    private val chatMessageRepository: ChatMessageRepository,
) : UnsettledIncomingPaymentsUseCase {
    override suspend fun countUnsettledIncomingPayments(): Result<Int> = runCancellableCatching {
        chatMessageRepository.getPayments().count { it.isIncoming && it.paymentStatus()?.isUnsettled() == true }
    }

    private fun ChatMessage.paymentStatus(): PaymentStatus? = (content as? ChatMessage.Content.CoinagePayment)?.status

    private fun PaymentStatus.isUnsettled(): Boolean = when (this) {
        PaymentStatus.Detecting, is PaymentStatus.Detected, is PaymentStatus.PartiallyClaimed -> true
        is PaymentStatus.Transferred,
        PaymentStatus.FailedDetection,
        PaymentStatus.FailedTransfer,
        PaymentStatus.ClaimWindowExpired,
        PaymentStatus.Reclaiming,
        is PaymentStatus.Reclaimed,
        PaymentStatus.ReclaimFailed -> false
    }
}
