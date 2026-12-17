package io.paritytech.polkadotapp.feature_products_impl.domain.spaBrowser

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.presentation.sharing.SharingManager
import org.junit.Test
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

class RealSpaBrowserInteractorTest {
    private val productId = ProductId.parse("app.dim2.paseo").getOrThrow()
    private val developmentProductId = ProductId.parse("localhost:3000").getOrThrow()

    private val sharingManager: SharingManager = mockk(relaxUnitFun = true)

    private val stack: Stack = mockk {
        every { productShareUrl(productId) } returns "https://paseo.li/app.dim2"
        every { productShareUrl(developmentProductId) } returns null
    }

    private fun interactorOn(stack: Stack?) = RealSpaBrowserInteractor(
        resolveProductUseCase = mockk(),
        integrationRepository = mockk(),
        chatRoomRepository = mockk(),
        sharingManager = sharingManager,
        dotNsTldProvider = mockk(),
        stack = stack,
    )

    @Test
    fun `share sends the link on the stack's web gateway`() {
        interactorOn(stack).share(productId)

        verify { sharingManager.shareText("https://paseo.li/app.dim2") }
    }

    @Test
    fun `share sends a development product's own link`() {
        interactorOn(stack).share(developmentProductId)

        verify { sharingManager.shareText("https://localhost:3000") }
    }

    @Test
    fun `share sends the product's own link when the build's stack did not open`() {
        interactorOn(stack = null).share(productId)

        verify { sharingManager.shareText("https://app.dim2.paseo") }
    }
}
