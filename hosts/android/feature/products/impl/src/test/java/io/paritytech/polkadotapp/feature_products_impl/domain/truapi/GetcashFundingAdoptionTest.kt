package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.slot
import io.parity.truapi.TrUAPIHostRuntime
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.HostRejection
import uniffi.truapi.ProductId
import uniffi.truapi.ProductValue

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
    private val runtime = mockk<TrUAPIHostRuntime> {
        coEvery { adoptGetcashFunding(any(), capture(handed)) } returns listOf("dot-assethub:1")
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

    private suspend fun adopt() = GetcashFundingAdoption(preferences, accounts, runtimeProvider).adoptStored()
}
