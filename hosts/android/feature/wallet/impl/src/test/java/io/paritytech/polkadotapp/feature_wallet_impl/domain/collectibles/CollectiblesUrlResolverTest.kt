package io.paritytech.polkadotapp.feature_wallet_impl.domain.collectibles

import android.net.Uri
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.mockkStatic
import io.mockk.unmockkAll
import io.paritytech.polkadotapp.common.utils.FeatureFlags
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Before
import org.junit.Test
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.PrivilegedProductEntry
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

class CollectiblesUrlResolverTest {
    private val remoteConfigService: RemoteConfigService = mockk {
        coEvery { getSyncedBoolean(CoreRemoteConfig.COLLECTIBLES_ENABLED) } returns Result.success(true)
    }

    @Before
    fun setUp() {
        mockkObject(FeatureFlags)
        every { FeatureFlags.isEnabled(FeatureOption.COLLECTIBLES) } returns true
        mockkStatic(Uri::class)
    }

    @After
    fun tearDown() = unmockkAll()

    // The stack names the network's Collectibles product, so a fixed name opens a page that exists on one network only.
    @Test
    fun `opens the Collectibles product the stack names`() = runTest {
        val stashPage = pageAt("https://stash.paseo")

        assertSame(stashPage, resolverOn(stackNaming("stash.paseo")).resolveUrl().getOrThrow())
    }

    // A build whose stack cannot be opened has no Collectibles product to open.
    @Test
    fun `no page without a stack`() = runTest {
        assertNull(resolverOn(null).resolveUrl().getOrThrow())
    }

    // The remote switch is how the card is pulled from every installed app without a release.
    @Test
    fun `no page when the remote switch is off`() = runTest {
        coEvery { remoteConfigService.getSyncedBoolean(CoreRemoteConfig.COLLECTIBLES_ENABLED) } returns Result.success(false)

        assertNull(resolverOn(stackNaming("stash.paseo")).resolveUrl().getOrThrow())
    }

    // Release and safetynet builds ship without collectibles whatever the remote switch says.
    @Test
    fun `no page in builds without collectibles`() = runTest {
        every { FeatureFlags.isEnabled(FeatureOption.COLLECTIBLES) } returns false

        assertNull(resolverOn(stackNaming("stash.paseo")).resolveUrl().getOrThrow())
    }

    private fun pageAt(url: String): Uri = mockk<Uri>().also { every { Uri.parse(url) } returns it }

    private fun stackNaming(collectibles: String): Stack = mockk {
        every { privilegedProducts() } returns listOf(
            PrivilegedProductEntry(ProductId.parse(collectibles).getOrThrow(), listOf(PrivilegedProductUsage.Collectibles))
        )
    }

    private fun resolverOn(stack: Stack?) = CollectiblesUrlResolver(stack, remoteConfigService)
}
