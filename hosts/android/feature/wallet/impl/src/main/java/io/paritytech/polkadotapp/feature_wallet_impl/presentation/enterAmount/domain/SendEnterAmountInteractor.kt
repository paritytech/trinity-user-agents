package io.paritytech.polkadotapp.feature_wallet_impl.presentation.enterAmount.domain

import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.util.fullId
import io.paritytech.polkadotapp.chains.util.planksFromAmount
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.validation.Validation
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.filterResultSuccessNotNull
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapResult
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.common.utils.progressStallReport.markRegion
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.ChatMessageSender
import io.paritytech.polkadotapp.feature_chats_api.domain.PeerLeftChatRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_coinage_api.domain.debug.CoinageDebugSettings
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.ExternalPaymentKey
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.ExternalPaymentPlanner
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.ExternalPaymentService
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.awaitTransferOutcome
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.HandedOffCoinsClaimWindow
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.PaymentAuthenticationUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.PrepareCoinageTransferUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.PreparedTransferMemo
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.TotalBalanceUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.prepareScheduledMemo
import io.paritytech.polkadotapp.feature_tokens_api.di.DigitalDollarChainAssetProvider
import io.paritytech.polkadotapp.feature_tokens_api.domain.ChainAssetProvider
import io.paritytech.polkadotapp.feature_transactions.api.data.origins.FreeTransactionOrigins
import io.paritytech.polkadotapp.feature_transactions.api.domain.model.Fee
import io.paritytech.polkadotapp.feature_transfers_api.data.repository.SendRecipientRepository
import io.paritytech.polkadotapp.feature_transfers_api.data.type.TokenTransfersTypeRegistry
import io.paritytech.polkadotapp.feature_transfers_api.domain.model.SendRecipient
import io.paritytech.polkadotapp.feature_transfers_api.domain.model.TransferArguments
import io.paritytech.polkadotapp.feature_wallet_impl.domain.model.AvailableToSendAmount
import io.paritytech.polkadotapp.feature_wallet_impl.domain.model.SendPlan
import io.paritytech.polkadotapp.feature_wallet_impl.domain.model.TransferMethod
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.withContext
import timber.log.Timber
import java.math.BigDecimal
import java.util.UUID
import javax.inject.Inject
import io.paritytech.polkadotapp.common.R as RCommon

interface SendEnterAmountInteractor {
    val sendValidation: Validation<SendValidationPayload>

    fun tokenBalance(): Flow<AvailableToSendAmount>

    suspend fun asset(): Chain.Asset

    suspend fun authenticateIfRequired(value: BigDecimal): Result<Unit>

    suspend fun estimateFee(recipient: AccountId, value: BigDecimal): Result<Fee>

    /**
     * Reports its progress into [diagnostics]; callers with no UI attached pass
     * [StalenessReportCollector.NoOp].
     */
    context(diagnostics: StalenessReportCollector)
    suspend fun send(value: BigDecimal, transferMethod: TransferMethod): Result<Unit>

    suspend fun plan(value: BigDecimal, transferMethod: TransferMethod): SendPlan?

    fun observeDebugWidgetsEnabled(): Flow<Boolean>

    fun observeRecipientLeftChat(transferMethod: TransferMethod): Flow<Boolean>
}

class RealSendEnterAmountInteractor @Inject constructor(
    @param:DigitalDollarChainAssetProvider private val chainAssetProvider: ChainAssetProvider,
    private val transfersTypeRegistry: TokenTransfersTypeRegistry,
    private val sendRecipientRepository: SendRecipientRepository,
    private val freeTransactionOrigins: FreeTransactionOrigins,
    private val chatMessageSender: ChatMessageSender,
    private val peerLeftChatRepository: PeerLeftChatRepository,
    private val prepareCoinageTransferUseCase: PrepareCoinageTransferUseCase,
    private val totalBalanceUseCase: TotalBalanceUseCase,
    private val externalPaymentService: ExternalPaymentService,
    private val externalPaymentPlanner: ExternalPaymentPlanner,
    private val coinageDebugSettings: CoinageDebugSettings,
    private val coroutineDispatchers: CoroutineDispatchers,
    private val timeProvider: TimeProvider,
    private val paymentAuthenticationUseCase: PaymentAuthenticationUseCase,
    override val sendValidation: SendValidation
) : SendEnterAmountInteractor {
    companion object {
        private const val WALLET_PAYMENT_ORIGIN = "native-payment"

        /**
         * How long a chat payment's transactions keep being rebuilt while their inputs are gone from the chain.
         * The same window the recipient's claim gets, so neither side gives up while the other still tries.
         */
        private val CHAT_PAYMENT_RETRY_WINDOW = HandedOffCoinsClaimWindow.duration
    }

    override suspend fun asset(): Chain.Asset = chainAssetProvider.asset()

    override suspend fun authenticateIfRequired(value: BigDecimal): Result<Unit> =
        paymentAuthenticationUseCase.authenticateIfRequired(asset().planksFromAmount(value))

    override fun tokenBalance(): Flow<AvailableToSendAmount> {
        return totalBalanceUseCase.subscribeTotalBalance()
            .mapResult {
                AvailableToSendAmount(
                    spendable = it.availablePrivate,
                    gainingPrivacy = it.gainingPrivacy.amount,
                    canSpendGainingPrivacy = it.gainingPrivacy.canSpendWithConfirmation,
                    chainAsset = asset(),
                )
            }
            .filterResultSuccessNotNull()
    }

    override suspend fun estimateFee(recipient: AccountId, value: BigDecimal): Result<Fee> {
        val asset = asset()

        return transfersTypeRegistry.typeFor(asset)
            .calculateFee(
                TransferArguments(
                    recipient = recipient,
                    amount = value.planksFromAmount(asset.precision),
                    origin = freeTransactionOrigins.freeTxFromWalletOrSigned(asset.chainId)
                )
            )
    }

    context(diagnostics: StalenessReportCollector)
    override suspend fun send(value: BigDecimal, transferMethod: TransferMethod): Result<Unit> = withContext(coroutineDispatchers.computation) {
        when (transferMethod) {
            is TransferMethod.CoinsViaChat -> checkRecipientInChat(transferMethod.recipient)
                .flatMap { sendCoinage(transferMethod.recipient, value) }
                .onSuccess { rememberRecipient(transferMethod.recipient) }

            is TransferMethod.UnloadIntoExternal -> sendExternalPayment(transferMethod.recipient, value)
        }
    }

    override suspend fun plan(value: BigDecimal, transferMethod: TransferMethod): SendPlan? = withContext(coroutineDispatchers.computation) {
        when (transferMethod) {
            is TransferMethod.CoinsViaChat ->
                prepareCoinageTransferUseCase.preparePlan(value).map(SendPlan::Coinage).getOrNull()

            is TransferMethod.UnloadIntoExternal -> {
                val amount = asset().planksFromAmount(value)
                externalPaymentPlanner.plan(amount).getOrNull()?.let(SendPlan::External)
            }
        }
    }

    override fun observeDebugWidgetsEnabled(): Flow<Boolean> = coinageDebugSettings.widgetsEnabledFlow()

    override fun observeRecipientLeftChat(transferMethod: TransferMethod): Flow<Boolean> = when (transferMethod) {
        is TransferMethod.CoinsViaChat -> peerLeftChatRepository.subscribeIsPeerLeft(transferMethod.recipient)
        is TransferMethod.UnloadIntoExternal -> flowOf(false)
    }

    private suspend fun checkRecipientInChat(recipient: AccountId): Result<Unit> {
        val recipientLeftChat = peerLeftChatRepository.subscribeIsPeerLeft(recipient).first()

        return if (recipientLeftChat) Result.failure(SendError.RecipientLeftChat) else Result.success(Unit)
    }

    context(diagnostics: StalenessReportCollector)
    private suspend fun sendCoinage(recipient: AccountId, value: BigDecimal): Result<Unit> =
        diagnostics.markRegion(RCommon.string.wallet_stall_sending) {
            prepareCoinageTransferUseCase.prepareScheduledMemo(value, retryUntil = timeProvider.now() + CHAT_PAYMENT_RETRY_WINDOW)
                // A refused commit throws to roll the message back; here it ends as a failed send.
                .flatMap { prepared -> runCancellableCatching { sendChatMessage(recipient, prepared) } }
                .onSuccess { Timber.d("CoinageTransfer: Successful") }
                .logFailure("Coinage transfer failed")
        }

    private suspend fun rememberRecipient(recipient: AccountId) {
        sendRecipientRepository.addSendRecipient(SendRecipient(accountId = recipient, fullChainAssetId = asset().fullId))
            .logFailure("Failed to remember send recipient")
    }

    private suspend fun sendExternalPayment(recipient: AccountId, value: BigDecimal): Result<Unit> {
        val amount = asset().planksFromAmount(value)

        val key = ExternalPaymentKey(origin = WALLET_PAYMENT_ORIGIN, id = UUID.randomUUID().toString())

        return externalPaymentService.initiatePayment(
            key = key,
            amount = amount,
            destination = recipient,
        )
            .flatMap { externalPaymentService.awaitTransferOutcome(key) }
            .logFailure("External payment failed")
    }

    /**
     * The message row is what carries the keys and what will be delivered from, so it is the moment the
     * handoff becomes real. Committing inside its transaction is the only placement where a crash cannot
     * either strand the coins or release keys a peer already has — and the commit also registers the
     * payment's transactions, which are built and submitted once this transaction has committed.
     */
    private suspend fun sendChatMessage(recipient: AccountId, prepared: PreparedTransferMemo) {
        val chatId = ChatId.fromContact(recipient)
        val content = ChatMessage.Content.CoinagePayment(
            totalValue = prepared.memo.totalValue,
            coinKeys = prepared.memo.coins.map { it.privateKey.value },
            status = ChatMessage.Content.CoinagePayment.Status.Detecting
        )
        chatMessageSender.sendUserMessage(
            chatId = chatId,
            content = content,
            onSaved = { prepared.handoffCommit.commit().getOrThrow() },
        )
    }
}
