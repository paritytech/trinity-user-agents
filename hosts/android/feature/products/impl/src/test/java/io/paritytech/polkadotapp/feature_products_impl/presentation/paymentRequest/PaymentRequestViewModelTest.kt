package io.paritytech.polkadotapp.feature_products_impl.presentation.paymentRequest

import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.chains.network.binding.intoBalance
import io.paritytech.polkadotapp.feature_products_impl.domain.paymentRequest.PaymentRequestContext
import io.paritytech.polkadotapp.feature_products_impl.domain.paymentRequest.PaymentRequestContext.Decision
import io.paritytech.polkadotapp.feature_products_impl.domain.paymentRequest.PaymentRequestStep
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import uniffi.truapi.ProductId

@OptIn(ExperimentalCoroutinesApi::class)
class PaymentRequestViewModelTest {
    private val router = mockk<ProductsRouter>(relaxed = true)
    private val context = PaymentRequestContext(
        productId = ProductId.parse("product.dot").getOrThrow(),
        amount = 5.toBigInteger().intoBalance(),
        step = PaymentRequestStep.Confirm,
    )

    @Before
    fun setUp() = Dispatchers.setMain(UnconfinedTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun viewModel() = PaymentRequestViewModel(router, context, mockk(relaxed = true), mockk(relaxed = true))

    @Test
    fun `approving answers approved and closes the sheet`() = runTest {
        viewModel().onApproveClicked()

        assertEquals(Decision.Approved, context.await())
        verify { router.closePaymentRequestPrompt() }
    }

    @Test
    fun `rejecting answers rejected and closes the sheet`() = runTest {
        viewModel().onRejectClicked()

        assertEquals(Decision.Rejected, context.await())
        verify { router.closePaymentRequestPrompt() }
    }

    /** The sheet can open after its request timed out as never shown. It has to close, and Approve must not count. */
    @Test
    fun `a request answered before its sheet opened closes the sheet and keeps its answer`() = runTest {
        context.dismissUnshown()
        val viewModel = viewModel()

        assertEquals(Decision.Rejected, viewModel.answered.first())

        viewModel.onApproveClicked()
        assertEquals(Decision.Rejected, context.await())
    }
}
