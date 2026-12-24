package io.paritytech.polkadotapp.feature_chats_impl.domain.extension

import io.paritytech.polkadotapp.chains.network.binding.Balance
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ChatExtensionContext
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.markMessageProcessed
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage.Content.CoinagePayment
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage.Content.CoinagePayment.Status
import io.paritytech.polkadotapp.feature_chats_api.domain.model.isIncoming
import io.paritytech.polkadotapp.feature_chats_api.domain.model.paymentContentOrNull
import io.paritytech.polkadotapp.feature_coinage_api.domain.common.formatCoinsToBalance
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.Coin
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinPrivateKey
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinageTransferDetection
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.HandedOffCoinsClaimWindow
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.ClaimReceivedCoinsUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.CoinageBalanceConverterUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.CoinagePaymentState
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.CoinagePaymentStatus
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.CoinagePaymentStatusUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.ReclaimHandedOffCoinsUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.isTerminal
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.lastOrNull
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.transformWhile
import kotlinx.coroutines.launch
import timber.log.Timber
import javax.inject.Inject
import kotlin.time.Duration.Companion.days
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

private const val COINAGE_LOG_TAG = "CoinageTransfer"

/** How long after a payment was sent its coins are still worth waiting for. */
private val CLAIM_RETRY_WINDOW = 7.days

/**
 * Keeps a payment message's status in step with the ledger, in both directions.
 *
 * Neither direction owns any state of its own. An outgoing payment is answered by our own coins' presence and
 * the status of whatever minted them; an incoming one by the group its claims were registered under, found
 * again from the message's id. That is why a restart mid-payment needs nothing to resume from: the message
 * says which coins, and the ledger says what happened to them.
 */
@OptIn(ExperimentalTime::class, ExperimentalCoroutinesApi::class)
class CoinagePaymentProcessingExtension @Inject constructor(
    private val paymentStatusUseCase: CoinagePaymentStatusUseCase,
    private val claimReceivedCoinsUseCase: ClaimReceivedCoinsUseCase,
    private val balanceConverterUseCase: CoinageBalanceConverterUseCase,
    private val reclaimHandedOffCoinsUseCase: ReclaimHandedOffCoinsUseCase,
    private val timeProvider: TimeProvider,
) : ChatExtension {
    companion object {
        const val ID = "CoinagePaymentProcessing"
    }

    override val id = ID

    override val activationStateExternallyControlled: Boolean = false

    context(chatExtensionContext: ChatExtensionContext)
    override fun startGlobalWork() {
        chatExtensionContext.scope.launch {
            chatExtensionContext.getUnprocessedMessages(contentTypes = listOf(CoinagePayment::class))
                .forEach { message -> processPayment(message) }
        }

        chatExtensionContext.subscribeNewMessages(contentTypes = listOf(CoinagePayment::class))
            .onEach { message -> processPayment(message) }
            .launchIn(chatExtensionContext.scope)
    }

    context(chatExtensionContext: ChatExtensionContext)
    private fun processPayment(message: ChatMessage) {
        val content = message.paymentContentOrNull() ?: return

        Timber.tag(COINAGE_LOG_TAG)
            .d("Payment processing message=${message.id} incoming=${message.isIncoming} coins=${content.coinKeys.size}")

        chatExtensionContext.scope.launch {
            runCancellableCatching {
                val accountIdsByCoinKey = accountIdsByCoinKey(message, content)

                if (accountIdsByCoinKey.isEmpty()) {
                    closeAsUnusable(message)
                } else {
                    settle(message, content, accountIdsByCoinKey)
                }
            }.onFailure { Timber.tag(COINAGE_LOG_TAG).e(it, "Payment processing failed message=${message.id}") }
        }
    }

    private fun accountIdsByCoinKey(message: ChatMessage, content: CoinagePayment): Map<CoinPrivateKey, AccountId> {
        val accountIdsByCoinKey = content.accountIdsByCoinKey()

        val unusable = content.coinKeys.size - accountIdsByCoinKey.size
        if (unusable > 0) {
            Timber.tag(COINAGE_LOG_TAG).w("Payment has unusable coin keys message=${message.id} unusable=$unusable")
        }

        return accountIdsByCoinKey
    }

    context(chatExtensionContext: ChatExtensionContext)
    private suspend fun closeAsUnusable(message: ChatMessage) {
        val status = if (message.isIncoming) Status.FailedTransfer else Status.FailedDetection

        modifyPaymentContent(message, status)
        with(chatExtensionContext) { markMessageProcessed(message) }
    }

    context(chatExtensionContext: ChatExtensionContext)
    private suspend fun settle(
        message: ChatMessage,
        content: CoinagePayment,
        accountIdsByCoinKey: Map<CoinPrivateKey, AccountId>,
    ) {
        val outcome = if (message.isIncoming) {
            claimStatuses(message, content, accountIdsByCoinKey.keys.toList())
        } else {
            handoffStatuses(message, accountIdsByCoinKey.values.toList()).map { Result.success(it) }
        }
            .distinctUntilChanged()
            .onEach { result -> result.onSuccess { status -> modifyPaymentContent(message, status) } }
            .lastOrNull()

        if (outcome?.isFailure == true) {
            Timber.tag(COINAGE_LOG_TAG).w("Payment claim could not be valued message=${message.id}")
            return
        }

        // Reaching the end of the flow is the finish, not any status seen along the way. An incoming
        // payment's claim keeps retrying while a coin is still there to be claimed, so a partial
        // Transferred is a progress report; treating it as the end is what settled a 1.00 payment as
        // 0.12. A claim cut short by shutdown throws instead, leaving the message for the next launch.
        logSettled(message, outcome?.getOrNull())
        with(chatExtensionContext) { markMessageProcessed(message) }
    }

    /**
     * Ours to claim: submit under the message's own group, then report what the ledger makes of it.
     *
     * Coins that have not appeared are waited for until [CLAIM_RETRY_WINDOW] after the payment was sent. It is
     * measured from the message rather than from now so that reopening the app cannot extend it, and it only
     * closes once the chain has answered. Coins that are on chain are claimed whenever they are seen.
     */
    private fun claimStatuses(
        message: ChatMessage,
        content: CoinagePayment,
        coinKeys: List<CoinPrivateKey>,
    ): Flow<Result<Status>> {
        val groupId = claimGroupOf(message.id)
        // TODO: this deadline is persisted in every durable claim's submission params. If it is ever changed,
        //  add a migration that updates the stored deadlines too
        val retryUntil = Instant.fromEpochMilliseconds(message.timestamp) + CLAIM_RETRY_WINDOW

        Timber.tag(COINAGE_LOG_TAG)
            .i("Payment claiming message=${message.id} group=${groupId.value} coins=${coinKeys.size} until=$retryUntil")

        return claimReceivedCoinsUseCase.claim(coinKeys, groupId, retryUntil)
            .flatMapLatest { detection ->
                detection.fold(
                    onSuccess = { claimStatusesOf(it, message, expected = content.totalValue).map { status -> Result.success(status) } },
                    onFailure = { flowOf(Result.failure(it)) },
                )
            }
    }

    private fun claimStatusesOf(
        detection: CoinageTransferDetection,
        message: ChatMessage,
        expected: Balance,
    ): Flow<Status> = flow {
        val remainingTime = claimWindowClosesAt(message) - timeProvider.now()

        when (detection) {
            is CoinageTransferDetection.NoCoinsOnChain -> {
                if (remainingTime.isPositive()) {
                    emit(detection.toPaymentStatus(expected))
                    delay(remainingTime)
                }

                emit(Status.ClaimWindowExpired)
            }

            is CoinageTransferDetection.NotClaimed ->
                emit(if (remainingTime.isPositive()) detection.toPaymentStatus(expected) else Status.ClaimWindowExpired)

            else -> emit(detection.toPaymentStatus(expected))
        }
    }

    /**
     * Ours until the peer takes them. Stops once every coin has been claimed or proven never to have existed,
     * since nothing after that can change.
     */
    private fun handoffStatuses(message: ChatMessage, accountIds: List<AccountId>): Flow<Status> {
        // Watched until every coin is beyond recall, not until it merely looks settled: a claim seen only
        // in a best-chain block can be forked away, and a closed message is one nothing is watching.
        return combine(
            paymentStatusUseCase.subscribeStatuses(accountIds),
            reclaimHandedOffCoinsUseCase.subscribeFailedReclaims(reclaimGroupOf(message.id)),
            claimWindowClosed(message),
        ) { states, failedReclaims, windowClosed ->
            states to states.toPaymentStatus(failedReclaims, windowClosed)
        }.transformWhile { (states, status) ->
            emit(status)

            states.isEmpty() || states.hasOngoing()
        }
    }

    private fun claimWindowClosed(message: ChatMessage): Flow<Boolean> = flow {
        val remainingTime = claimWindowClosesAt(message) - timeProvider.now()

        if (remainingTime.isPositive()) {
            emit(false)
            delay(remainingTime)
        }

        emit(true)
    }

    private fun claimWindowClosesAt(message: ChatMessage): Instant =
        HandedOffCoinsClaimWindow.closesAt(message.timestampInstant)

    /**
     * Whether anything about this payment could still change.
     *
     * Knowing nothing counts as ongoing. An empty read is not a payment with nothing left to do — it is one
     * we cannot yet say anything about, and treating the two alike would close it for good on the single
     * reading that carries no information.
     */
    private fun Map<AccountId, CoinagePaymentState>.hasOngoing(): Boolean {
        return values.any { !it.status.isTerminal }
    }

    /**
     * What the message says now, which is a different question from whether to keep watching.
     *
     * This reports what the best chain shows, so a payment reads as claimed the moment the peer takes it
     * rather than a whole finality later. Whether it may be *closed* is [hasOngoing]'s business, and that
     * one does wait for finality.
     */
    private suspend fun Map<AccountId, CoinagePaymentState>.toPaymentStatus(
        failedReclaims: Set<AccountId>,
        claimWindowClosed: Boolean,
    ): Status {
        val claimed = coinsMatching { it is CoinagePaymentStatus.Claimed }
        val awaiting = coinsMatching { it is CoinagePaymentStatus.AwaitingClaim }
        val reclaiming = coinsMatching { it is CoinagePaymentStatus.Reclaiming }
        val reclaimed = coinsMatching { it is CoinagePaymentStatus.Reclaimed }

        // Coins the peer has yet to take: on chain waiting, or not yet minted. Not the same as unproven —
        // a claim seen in a best block has been taken, whether or not it can still be rolled back.
        val outstanding = coinsMatching {
            it is CoinagePaymentStatus.AwaitingClaim || it is CoinagePaymentStatus.Detecting
        }

        return when {
            isEmpty() -> Status.Detecting

            reclaiming.isNotEmpty() -> Status.Reclaiming

            awaiting.any { it.accountId in failedReclaims } -> Status.ReclaimFailed

            claimWindowClosed && awaiting.isNotEmpty() -> Status.ClaimWindowExpired

            reclaimed.isNotEmpty() -> Status.Reclaimed(valueOf(reclaimed))

            // Something is still to be taken. A large payment is minted by several transactions, so its
            // coins appear in waves; calling it transferred for the wave already taken makes the message
            // announce a shortfall against an amount the rest of it is still on its way to make up.
            outstanding.isNotEmpty() -> if (awaiting.isEmpty() && claimed.isEmpty()) {
                Status.Detecting
            } else {
                Status.Detected(valueOf(awaiting + claimed))
            }

            // Nothing left to take: what was minted has been taken and anything else never existed, so a
            // shortfall here is real.
            claimed.isNotEmpty() -> Status.Transferred(valueOf(claimed))

            else -> Status.FailedDetection
        }
    }

    private fun Map<AccountId, CoinagePaymentState>.coinsMatching(predicate: (CoinagePaymentStatus) -> Boolean) =
        values.filter { predicate(it.status) }.map { it.coin }

    private suspend fun valueOf(coins: List<Coin>) =
        balanceConverterUseCase.create()
            .map { it.formatCoinsToBalance(coins) }
            .logFailure("Failed to value payment coins")
            .getOrDefault(Balance.ZERO)

    context(chatExtensionContext: ChatExtensionContext)
    private suspend fun modifyPaymentContent(message: ChatMessage, status: Status) {
        val content = message.paymentContentOrNull() ?: return

        Timber.tag(COINAGE_LOG_TAG)
            .d("Payment status message=${message.id} incoming=${message.isIncoming} status=$status")

        chatExtensionContext.modifyMessage(message.chatId, message.id, content.copy(status = status))
    }

    private fun logSettled(message: ChatMessage, status: Status?) {
        val (outcome, group) = when {
            message.isIncoming -> "claimed" to claimGroupOf(message.id).value
            status is Status.Reclaimed -> "reclaimed" to reclaimGroupOf(message.id).value
            else -> "collectedByPeer" to "none"
        }

        Timber.tag(COINAGE_LOG_TAG).i("Payment settled message=${message.id} outcome=$outcome group=$group status=$status")
    }
}

/**
 * [expected] stands in for the amount while claiming is still under way: what is worth reporting then is the
 * whole payment we are working towards, not the nothing that has landed so far.
 */
private fun CoinageTransferDetection.toPaymentStatus(expected: Balance): Status = when (this) {
    is CoinageTransferDetection.Detecting,
    is CoinageTransferDetection.NoCoinsOnChain -> Status.Detecting
    is CoinageTransferDetection.Claiming -> Status.Detected(expected)
    is CoinageTransferDetection.ClaimingRest -> Status.PartiallyClaimed(claimed)

    // Both are the last word, and Transferred is what the message reads as final. A shortfall shows because
    // the amount is less than the message's own, which is only ever true once claiming is over.
    is CoinageTransferDetection.Claimed -> Status.Transferred(amount)
    is CoinageTransferDetection.ClaimedPartially -> Status.Transferred(claimed)

    is CoinageTransferDetection.NotClaimed -> Status.FailedTransfer
}
