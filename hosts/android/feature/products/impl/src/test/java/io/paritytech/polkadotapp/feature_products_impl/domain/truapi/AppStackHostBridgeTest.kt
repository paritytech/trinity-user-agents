package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import dagger.Lazy
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.chains.multiNetwork.chain.ChainSyncService
import io.paritytech.polkadotapp.feature_products_impl.presentation.stackNotice.StackNotices
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.StackMismatch
import uniffi.truapi.StackNotice
import uniffi.truapi.StackNoticeAudience
import uniffi.truapi.StackNoticeTracker
import uniffi.truapi.StackStatus

class AppStackHostBridgeTest {
    private val tracker = StackNoticeTracker(StackNoticeAudience.TESTERS)
    private val notices = StackNotices(Lazy { tracker })
    private val chainSync = mockk<ChainSyncService>(relaxed = true)
    private val bridge = AppStackHostBridge(notices, chainSync)

    // The core reports a chain that answered with another genesis hash only through this bridge, so the banner is
    // the one place a tester learns why that chain's features fail.
    @Test
    fun `a chain the core refused shows as out of service`() {
        bridge.stackChanged(status(StackMismatch.GenesisHash(role = "AssetHub", named = hash(1), answered = hash(2))))

        assertEquals(StackNotice.ChainsOutOfService(listOf("Hub Chain")), notices.shown.value)
    }

    // The chain sync takes the chain config again only when it hears of the change, or the wallet keeps the payment
    // asset Remote Config lists until the next launch.
    @Test
    fun `a changed chain config reaches the chain sync`() {
        bridge.chainConfigChanged()

        verify(exactly = 1) { chainSync.requestSync() }
    }

    private fun hash(fill: Int) = ByteArray(32) { fill.toByte() }

    private fun status(vararg mismatches: StackMismatch) = StackStatus(
        descriptor = "{}",
        generation = "1",
        stale = false,
        expired = false,
        restartRequired = false,
        lastRefresh = null,
        mismatches = mismatches.toList(),
    )
}
