package io.paritytech.polkadotapp.tools_backup_impl.domain

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.novasama.substrate_sdk_android.extensions.fromHex
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeysService
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PrfPasskey
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import java.util.TimeZone
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

private const val WALLET_PRF_SALT_HEX = "7a0b0fb21e0cb980458f5d39bb4aca2698ac489327a15d4d113f5d160f85818e"

@OptIn(ExperimentalTime::class)
private val CREATED_AT = Instant.parse("2026-11-26T12:00:00Z")

@OptIn(ExperimentalTime::class)
class RealWalletPasskeysServiceTest {
    private val passkeyId = PasskeyId("cGFzc2tleS1h")
    private val prfOutput = ByteArray(32) { it.toByte() }
    private val walletPrfSalt = WALLET_PRF_SALT_HEX.fromHex()

    private val passkeysService = mockk<PasskeysService>()
    private val timeProvider = mockk<TimeProvider> { every { now() } returns CREATED_AT }
    private val service = RealWalletPasskeysService(passkeysService, timeProvider)
    private val machineTimeZone = TimeZone.getDefault()

    @Before
    fun setUp() {
        TimeZone.setDefault(TimeZone.getTimeZone("UTC"))
    }

    @After
    fun tearDown() {
        TimeZone.setDefault(machineTimeZone)
    }

    @Test
    fun `wallet entropy is the first 16 bytes of the PRF output`() = runTest {
        withRegistration()

        val wallet = service.createWalletPasskey().getOrThrow()

        assertEquals(passkeyId, wallet.passkeyId)
        assertArrayEquals(prfOutput.copyOf(16), wallet.entropy)
    }

    @Test
    fun `a new wallet passkey is named after its creation date and evaluates the wallet salt`() = runTest {
        withRegistration()

        service.createWalletPasskey()

        coVerify { passkeysService.registerPrfPasskey("Polkadot App", "26 Nov 2026", match(::isWalletSalt)) }
    }

    @Test
    fun `the same PRF output restores the wallet it created`() = runTest {
        withRegistration()
        coEvery { passkeysService.getPrfPasskey(any()) } returns Result.success(prfPasskey())

        val created = service.createWalletPasskey().getOrThrow()
        val restored = service.recoverWalletFromPasskey().getOrThrow()

        assertArrayEquals(created.entropy, restored.entropy)
    }

    @Test
    fun `recovery lets the user pick any passkey for the wallet salt`() = runTest {
        coEvery { passkeysService.getPrfPasskey(any()) } returns Result.success(prfPasskey())

        service.recoverWalletFromPasskey()

        coVerify(exactly = 1) { passkeysService.getPrfPasskey(match(::isWalletSalt)) }
    }

    private fun withRegistration() {
        coEvery { passkeysService.registerPrfPasskey(any(), any(), any()) } returns Result.success(prfPasskey())
    }

    private fun prfPasskey(): PrfPasskey = PrfPasskey(passkeyId, prfOutput.copyOf())

    private fun isWalletSalt(salt: ByteArray): Boolean = salt.contentEquals(walletPrfSalt)
}
