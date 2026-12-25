package io.paritytech.polkadotapp.feature_products_impl.domain.bot.external

import android.content.Context
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ExternalExtension
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductIntegrationRepository
import io.paritytech.polkadotapp.feature_products_impl.data.storage.ProductRoomFooterStorage
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductBotFactory
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatExtension
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatExtensionOrigin
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatSurfaces
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductMessageRenders
import io.paritytech.polkadotapp.feature_products_impl.domain.product.IntegrationType
import io.paritytech.polkadotapp.test_shared.TestCoroutineDispatchers
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertSame
import org.junit.Test
import uniffi.truapi.PlacedChat
import uniffi.truapi.PrivilegedProductEntry
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

class ProductExternalExtensionProviderTest {
    private val jollity = Product(ProductId.parse("dim2.paseo").getOrThrow(), "Jollity", icon = null)
    private val playground = Product(ProductId.parse("truapi-playground.paseo").getOrThrow(), "TrUAPI Playground", icon = null)

    private val integrationRepository: ProductIntegrationRepository = mockk()
    private val hostPlacedProducts: HostPlacedProducts = mockk()
    private val provider = ProductExternalExtensionProvider(
        integrationRepository,
        ProductBotFactory(mockk<Context>(relaxed = true), mockk(), ProductChatSurfaces(), mockk(), mockk(), mockk<ProductRoomFooterStorage> { every { read(any()) } returns emptyMap() }, ProductMessageRenders(TestCoroutineDispatchers(Dispatchers.Unconfined), emptySet())),
        hostPlacedProducts,
    )

    private suspend fun extensions(stored: List<Product>, placed: List<Product>): List<ProductChatExtension> {
        every { integrationRepository.observeProductsByType(IntegrationType.Chat) } returns flowOf(stored)
        every { hostPlacedProducts.observe() } returns flowOf(placed)

        return provider.observeExtensions().first().map { it as ProductChatExtension }
    }

    @Test
    fun `an installed chat product is listed as its extension`() = runTest {
        val extensions = extensions(stored = listOf(playground), placed = emptyList())

        assertEquals(listOf(playground to ProductChatExtensionOrigin.InstalledByUser), extensions.map { it.product to it.origin })
    }

    // The stack names the chat products, so a host chat appears without any install.
    @Test
    fun `places the stack's chat product in host chats`() = runTest {
        val context: Context = mockk(relaxed = true)
        val stackGame = ProductId.parse("dim2.test").getOrThrow()
        val stack: Stack = mockk {
            every { privilegedProducts() } returns listOf(
                PrivilegedProductEntry(stackGame, listOf(PrivilegedProductUsage.Chat(PlacedChat("jollity", "Jollity"))))
            )
        }
        val provider = ProductExternalExtensionProvider(
            integrationRepository,
            ProductBotFactory(context, mockk(), ProductChatSurfaces(), mockk(), mockk(), mockk<ProductRoomFooterStorage> { every { read(any()) } returns emptyMap() }, ProductMessageRenders(TestCoroutineDispatchers(Dispatchers.Unconfined), emptySet())),
            HostPlacedProducts(stack),
        )
        every { integrationRepository.observeProductsByType(IntegrationType.Chat) } returns flowOf(emptyList())

        val placed = provider.observeExtensions().first().map { (it as ProductChatExtension).product.id }

        assertEquals(listOf(stackGame), placed)
    }

    // Unioned rather than written to the product tables, as Pocket does with its pinned card:
    // nothing installs it, so nothing can uninstall it either.
    @Test
    fun `a host-placed product is listed with no stored row, marked as placed`() = runTest {
        val extensions = extensions(stored = listOf(playground), placed = listOf(jollity))

        assertEquals(
            listOf(jollity to ProductChatExtensionOrigin.PlacedByHost, playground to ProductChatExtensionOrigin.InstalledByUser),
            extensions.map { it.product to it.origin },
        )
    }

    // The extension registry stops and restarts an extension whose product changed, and with it
    // the worker. The placed product must stay the one listed, so an install from the browser
    // changes nothing; the room's own name and icon come from the product's createRoom.
    @Test
    fun `a host-placed product the user also installed is listed once, as the placed one`() = runTest {
        val installed = Product(jollity.id, "DIM2", icon = null)

        val extensions = extensions(stored = listOf(installed), placed = listOf(jollity))

        assertEquals(listOf(jollity), extensions.map { it.product })
    }

    /** The lists emitted before and after [change]. */
    private fun TestScope.listed(change: () -> Unit): List<List<ExternalExtension>> {
        val lists = mutableListOf<List<ExternalExtension>>()
        val collector = launch { provider.observeExtensions().collect { lists += it } }
        runCurrent()
        change()
        runCurrent()
        collector.cancel()
        return lists
    }

    // The registry keeps running the first instance it was handed, while the feed draws through
    // the latest list: a second instance would never be started and its cells would never draw.
    @Test
    fun `a product listed again keeps the extension it already has`() = runTest {
        val installed = MutableStateFlow(emptyList<Product>())
        every { integrationRepository.observeProductsByType(IntegrationType.Chat) } returns installed
        every { hostPlacedProducts.observe() } returns flowOf(listOf(jollity))

        val lists = listed { installed.value = listOf(playground) }

        assertSame(lists[0].single(), lists[1].first())
        assertEquals(listOf(jollity, playground), lists[1].map { (it as ProductChatExtension).product })
    }

    @Test
    fun `a product whose listing changed gets a new extension, its unchanged neighbour keeps its own`() = runTest {
        val installed = MutableStateFlow(listOf(playground))
        every { integrationRepository.observeProductsByType(IntegrationType.Chat) } returns installed
        every { hostPlacedProducts.observe() } returns flowOf(listOf(jollity))

        val lists = listed { installed.value = listOf(Product(playground.id, "Playground", icon = null)) }

        assertSame(lists[0][0], lists[1][0])
        assertNotSame(lists[0][1], lists[1][1])
        assertEquals(listOf(jollity.id, playground.id), lists[1].map { (it as ProductChatExtension).product.id })
    }
}
