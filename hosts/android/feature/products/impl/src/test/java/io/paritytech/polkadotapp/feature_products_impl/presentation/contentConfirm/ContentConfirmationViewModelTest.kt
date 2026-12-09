package io.paritytech.polkadotapp.feature_products_impl.presentation.contentConfirm

import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_products_api.model.ProductAccountId
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ContentConfirmationContextHolder
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmationContext
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.RequesterIcon
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.SigningAccountUi
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.SigningContent
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.TransactionSignUiState
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import uniffi.truapi.ImageFormat
import uniffi.truapi.ImageReference
import uniffi.truapi.ProductId

@OptIn(ExperimentalCoroutinesApi::class)
class ContentConfirmationViewModelTest {
    private val router = mockk<ProductsRouter>(relaxed = true)
    private val owner = ProductId.parse("owner.dot").getOrThrow()
    private val icon = ImageReference.Bulletin("icon-cid", ImageFormat.PNG)
    private val context = TrUAPIConfirmationContext(
        TrUAPIConfirmation.Content(
            requesterProductId = ProductId.parse("caller.dot").getOrThrow(),
            requesterName = "Caller",
            requesterIcon = icon,
            callName = "System.remark",
            detailsJson = "{}",
            account = SigningAccount.Product(ProductAccountId(owner, DerivationIndex32.fromUInt(0u))),
        ),
    )

    @Before
    fun setUp() = Dispatchers.setMain(UnconfinedTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun viewModel() = ContentConfirmationViewModel(router, context, ContentConfirmationContextHolder())

    /** The sheet shows only what the core rendered, so nothing is left to decode or look up. */
    @Test
    fun `the sheet shows the rendered confirmation as given`() = runTest {
        val expected = TransactionSignUiState(
            requesterName = "Caller",
            requesterIcon = RequesterIcon.Bulletin(icon),
            content = SigningContent.Transaction(callName = "System.remark", detailsJson = "{}"),
            signingAccount = SigningAccountUi.Product(owner, "0"),
        )

        val state = viewModel().state.value as LoadingState.Loaded

        assertEquals(expected, state.data)
    }

    @Test
    fun `approving answers the core yes and closes the sheet`() = runTest {
        viewModel().onApproveClicked()

        assertEquals(true, context.await())
        verify { router.closeContentConfirmation() }
    }

    @Test
    fun `rejecting answers the core no and closes the sheet`() = runTest {
        viewModel().onRejectClicked()

        assertEquals(false, context.await())
        verify { router.closeContentConfirmation() }
    }
}
