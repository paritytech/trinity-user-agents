package io.paritytech.polkadotapp.feature_products_impl.presentation

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.presentation.widget.JsImageResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductsMessageContent
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductWorker
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.RenderedMessage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import uniffi.truapi.ProductId

class ProductsMessageViewModelMaterialsTest {
    private val testDispatcher = StandardTestDispatcher()
    private val product = Product(ProductId.parse("dim2.dot").getOrThrow(), "Jollity", icon = null)

    @Before
    fun setUp() = Dispatchers.setMain(testDispatcher)

    @After
    fun tearDown() = Dispatchers.resetMain()

    // Nodes are numbered by their place in the tree, so materials of another tree would draw on the wrong nodes.
    @Test
    fun `the card shows each tree with the materials the worker drew it with`() = runTest(testDispatcher) {
        val first = RenderedMessage(JsWidget.Materials(node = 0, children = emptyList()), materials = mockk())
        val second = RenderedMessage(JsWidget.Materials(node = 0, children = listOf(JsWidget.Spacer())), materials = mockk())
        val drawn = MutableStateFlow(Result.success(first))
        val worker: ProductWorker = mockk {
            every { renderMessage(ProductChatIdParameter("room"), "m1", "card", any()) } returns drawn
        }
        val viewModel = viewModelFor(worker)

        advanceUntilIdle()
        val shownFirst = viewModel.state.value
        drawn.value = Result.success(second)
        advanceUntilIdle()

        assertEquals(listOf(LoadingState.Loaded(first), LoadingState.Loaded(second)), listOf(shownFirst, viewModel.state.value))
    }

    private fun viewModelFor(worker: ProductWorker) = ProductsMessageViewModel(
        content = ProductsMessageContent("card", ByteArray(0).toDataByteArray()),
        messageId = "m1",
        worker = worker,
        product = product,
        roomId = "room",
        imageResolver = JsImageResolver { null },
        materialsGl = mockk(),
        materialImages = mockk(),
        renderObservers = emptySet(),
    )

    @Test
    fun `the chat card's slot frees its pixels when hidden`() {
        assertEquals(false, viewModelFor(mockk(relaxed = true)).materials.keepsPixelsWhenHidden)
    }
}
