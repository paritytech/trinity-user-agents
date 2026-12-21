package io.paritytech.polkadotapp.feature_wallet_impl.presentation.enterAmount.domain

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.network.binding.intoBalance
import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_chats_api.domain.ChatMessageSender
import io.paritytech.polkadotapp.feature_chats_api.domain.PeerLeftChatRepository
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.ExternalPaymentService
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.PaymentStatus
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinPrivateKey
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.StrategyType
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.TransferCoinEntry
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.TransferMemo
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.TransferPlan
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.ValueExponent
import io.paritytech.polkadotapp.feature_coinage_api.domain.transaction.model.CoinageHandoffCommit
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.PrepareCoinageTransferUseCase
import io.paritytech.polkadotapp.feature_coinage_api.domain.usecase.PreparedTransferMemo
import io.paritytech.polkadotapp.feature_wallet_impl.domain.model.TransferMethod
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import java.math.BigDecimal
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

class RealSendEnterAmountInteractorTest {
    private val externalPaymentService = mockk<ExternalPaymentService>()
    private val coinKey: CoinPrivateKey = byteArrayOf(1).toDataByteArray()
    private val accountId: AccountId = coinKey.value.intoAccountId()

    private val memo = TransferMemo(
        coins = listOf(TransferCoinEntry(coinKey, ValueExponent(0))),
        totalValue = 1.intoBalance(),
    )

    @Test
    fun `fails the send when the chat handoff commit is refused`() = runTest {
        val error = IllegalStateException("handed off meanwhile")
        val refused = mockk<CoinageHandoffCommit> {
            coEvery { commit() } returns Result.failure(error)
        }
        val interactor = interactor(StandardTestDispatcher(testScheduler), refused)

        val send = with(StalenessReportCollector.NoOp) {
            interactor.send(BigDecimal.ONE, TransferMethod.CoinsViaChat(accountId))
        }

        assertEquals(Result.failure<Unit>(error), send)
    }

    @Test
    fun `an address payment can fail after registration and must report that outcome`() = runTest {
        coEvery { externalPaymentService.initiatePayment(any(), 100.intoBalance(), accountId) } returns Result.success(Unit)
        every { externalPaymentService.subscribePaymentStatus(any()) } returns flowOf(
            PaymentStatus.Processing,
            PaymentStatus.Failed("transfer failed"),
        )
        val interactor = interactor(StandardTestDispatcher(testScheduler), mockk())

        val send = with(StalenessReportCollector.NoOp) {
            interactor.send(BigDecimal.ONE, TransferMethod.UnloadIntoExternal(accountId))
        }

        assertEquals("transfer failed", send.exceptionOrNull()?.message)
    }

    private fun interactor(
        dispatcher: CoroutineDispatcher,
        handoffCommit: CoinageHandoffCommit,
    ) = RealSendEnterAmountInteractor(
        chainAssetProvider = mockk { coEvery { asset() } returns mockk { every { precision } returns 2 } },
        transfersTypeRegistry = mockk(),
        sendRecipientRepository = mockk(),
        freeTransactionOrigins = mockk(),
        chatMessageSender = chatMessageSender(),
        peerLeftChatRepository = mockk<PeerLeftChatRepository> { every { subscribeIsPeerLeft(any()) } returns flowOf(false) },
        prepareCoinageTransferUseCase = prepareUseCase(handoffCommit),
        totalBalanceUseCase = mockk(),
        externalPaymentService = externalPaymentService,
        externalPaymentPlanner = mockk(),
        coinageDebugSettings = mockk(),
        coroutineDispatchers = mockk<CoroutineDispatchers> { every { computation } returns dispatcher },
        timeProvider = mockk { every { now() } returns Instant.fromEpochMilliseconds(0) },
        paymentAuthenticationUseCase = mockk(),
        sendValidation = mockk(),
    )

    // Runs onSaved as the message transaction does, so whatever it throws leaves the send as it would at runtime.
    private fun chatMessageSender() = mockk<ChatMessageSender> {
        coEvery { sendUserMessage(any(), any(), any(), any(), any()) } coAnswers {
            arg<suspend () -> Unit>(4).invoke()
            mockk()
        }
    }

    // mockk resolves a Result return through kotlin-reflect, which rejects context-parameter functions.
    private fun prepareUseCase(handoffCommit: CoinageHandoffCommit) = object : PrepareCoinageTransferUseCase {
        private val plan = TransferPlan(StrategyType.ExactCoins(emptyList()))

        override suspend fun preparePlan(amount: BigDecimal) = Result.success(plan)

        @OptIn(ExperimentalTime::class)
        context(diagnostics: StalenessReportCollector)
        override suspend fun prepareScheduledMemo(plan: TransferPlan, retryUntil: Instant) =
            Result.success(PreparedTransferMemo(memo, handoffCommit))
    }
}
