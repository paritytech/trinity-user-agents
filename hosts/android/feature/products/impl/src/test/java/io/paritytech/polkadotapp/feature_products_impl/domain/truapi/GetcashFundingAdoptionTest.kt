package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.parity.truapi.TrUAPIHostRuntime
import io.paritytech.polkadotapp.chains.network.binding.intoBalance
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.ExternalPaymentKey
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.ExternalPaymentService
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.PaymentContext
import io.paritytech.polkadotapp.feature_coinage_api.domain.externalPayment.SettledPayment
import io.paritytech.polkadotapp.feature_products_impl.data.repository.TopUpRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.topUpRequest.PaymentTopUpId
import io.paritytech.polkadotapp.feature_products_impl.domain.topUpRequest.TopUpOperation
import io.paritytech.polkadotapp.feature_products_impl.domain.topUpRequest.TopUpStatus
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.HostRejection
import uniffi.truapi.ProductId
import uniffi.truapi.ProductValue
import uniffi.truapi.SettledTopUp
import java.math.BigInteger
import kotlin.time.ExperimentalTime
import kotlin.time.Instant
import uniffi.truapi.SettledPayment as SettledCorePayment

// Before the core held product storage, the app kept it in its preferences as `ProductStorage.<productId>.<key>`.
class GetcashFundingAdoptionTest {
    private val stored = mutableMapOf(
        "ProductStorage.getcash.dot.getsome.funding.jobs" to "0x7b7d",
        "ProductStorage.getcash.dot.getsome:requests" to "5b5d",
        "ProductStorage.other.dot.theme" to "01",
        "unrelated" to "02",
    )
    private val preferences = mockk<Preferences> {
        every { fieldsStartingWith(any()) } answers { stored.keys.filter { it.startsWith(firstArg<String>()) } }
        every { getString(any<String>()) } answers { stored[firstArg()] }
        every { removeField(any()) } answers { stored.remove(firstArg<String>()) }
    }
    private val accounts = mockk<AccountRepository> {
        coEvery { getWalletAccount() } returns mockk()
    }
    private val handed = slot<List<ProductValue>>()
    private val handedTopUps = slot<List<SettledTopUp>>()
    private val handedPayments = slot<List<SettledCorePayment>>()
    private val runtime = mockk<TrUAPIHostRuntime> {
        coEvery { adoptGetcashFunding(any(), capture(handed)) } returns listOf("dot-assethub:1")
        coEvery { adoptGetcashHistory(any(), capture(handedTopUps), capture(handedPayments)) } returns Unit
    }
    private val getcash = ProductId.parse("getcash.dot").getOrThrow()
    private val topUps = mockk<TopUpRepository> {
        coEvery { settled(getcash) } returns listOf(
            topUp("0a", TopUpStatus.Claimed(finalized = true)),
            topUp("0b", TopUpStatus.ClaimedPartially(balance(40))),
            topUp("0c", TopUpStatus.NotClaimed),
        )
    }
    private val payments = mockk<ExternalPaymentService> {
        coEvery { settledPayments("getcash.dot") } returns Result.success(
            listOf(
                SettledPayment(
                    context = PaymentContext(
                        key = ExternalPaymentKey(origin = "getcash.dot", id = "0d"),
                        amount = balance(100),
                        destination = ByteArray(32) { 7 }.intoAccountId(),
                    ),
                    paid = balance(90),
                    createdAtMillis = 1_000,
                    settledAtMillis = 2_000,
                )
            )
        )
    }
    private val runtimeProvider = mockk<TrUAPIHostRuntimeProvider> {
        coEvery { runtime() } returns Result.success(runtime)
    }

    @Test
    fun `hands the core every value getcash stored and then removes them`() = runTest {
        adopt()

        coVerify(exactly = 1) { runtime.adoptGetcashFunding(ProductId.parse("getcash.dot").getOrThrow(), any()) }
        assertEquals(listOf("getsome.funding.jobs", "getsome:requests"), handed.captured.map { it.key })
        assertArrayEquals("{}".toByteArray(), handed.captured.first().value)
        assertArrayEquals("[]".toByteArray(), handed.captured.last().value)
        assertEquals(setOf("ProductStorage.other.dot.theme", "unrelated"), stored.keys)
    }

    @Test
    fun `hands the core the top-ups and payments the app settled for getcash`() = runTest {
        adopt()

        assertEquals(
            listOf(
                SettledTopUp("0a".repeat(32), "100", 1_000uL, "100"),
                SettledTopUp("0b".repeat(32), "100", 1_000uL, "40"),
                SettledTopUp("0c".repeat(32), "100", 1_000uL, "0"),
            ),
            handedTopUps.captured,
        )
        val payment = handedPayments.captured.single()
        assertEquals(listOf("0d", "100", "90"), listOf(payment.id, payment.amount, payment.paid))
        assertEquals(1_000uL to 2_000uL, payment.createdAtMs to payment.settledAtMs)
        assertArrayEquals(ByteArray(32) { 7 }, payment.destination)
    }

    // The next launch hands both over again.
    @Test
    fun `keeps the values when the core does not take the history`() = runTest {
        coEvery { runtime.adoptGetcashHistory(any(), any(), any()) } throws HostRejection.Rejected("unreadable")

        adopt()

        assertEquals(4, stored.size)
    }

    // The next launch hands them over again.
    @Test
    fun `keeps the values when the core does not take them`() = runTest {
        coEvery { runtime.adoptGetcashFunding(any(), any()) } throws HostRejection.Rejected("no wallet is signed in")

        adopt()

        assertEquals(4, stored.size)
    }

    @Test
    fun `leaves the core alone when getcash stored nothing`() = runTest {
        stored.keys.removeAll { it.contains("getsome") }

        adopt()

        coVerify(exactly = 0) { runtimeProvider.runtime() }
    }

    // Removing it would lose what it holds, and the core cannot read it.
    @Test
    fun `leaves a value that is not hex where it is`() = runTest {
        stored["ProductStorage.getcash.dot.getsome:probed"] = "not hex"

        adopt()

        assertEquals(listOf("getsome.funding.jobs", "getsome:requests"), handed.captured.map { it.key })
        assertEquals("not hex", stored["ProductStorage.getcash.dot.getsome:probed"])
    }

    private suspend fun adopt() =
        GetcashFundingAdoption(preferences, accounts, runtimeProvider, topUps, payments).adoptStored()

    private fun balance(planks: Long) = BigInteger.valueOf(planks).intoBalance()

    @OptIn(ExperimentalTime::class)
    private fun topUp(idByte: String, outcome: TopUpStatus) = TopUpOperation(
        id = PaymentTopUpId.fromHex(idByte.repeat(32)).getOrThrow(),
        productId = getcash,
        amount = balance(100),
        startedAt = Instant.fromEpochMilliseconds(1_000),
        outcome = outcome,
    )
}
