package io.paritytech.polkadotapp.app.root.deeplink.videogame

import android.net.Uri
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_products_api.domain.game.ProductGameReminder
import io.paritytech.polkadotapp.feature_videogame_impl.VideoGameRouter
import io.paritytech.polkadotapp.test_shared.TestCoroutineDispatchers
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.doThrow
import org.mockito.Mockito.inOrder
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.verify
import uniffi.truapi.PlacedChat
import uniffi.truapi.PrivilegedProductEntry
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

class VideoGameDeepLinkHandlerTest {
    private val game = ProductId.parse("dim2.dot").getOrThrow()
    private val other = ProductId.parse("acme.dot").getOrThrow()

    private val router: VideoGameRouter = mock(VideoGameRouter::class.java)
    private val reminder: ProductGameReminder = mock(ProductGameReminder::class.java)
    private val accountRepository: AccountRepository = mock(AccountRepository::class.java)

    private val stack: Stack = mockk {
        every { privilegedProducts() } returns listOf(
            PrivilegedProductEntry(game, listOf(PrivilegedProductUsage.Chat(PlacedChat("jollity", "Jollity"))))
        )
    }

    private val handler = handlerOn(stack)

    @Test
    fun `a valid reminder link opens before cancelling its reminder`() = runBlocking<Unit> {
        handle(reminderLink(game))

        val order = inOrder(reminder, accountRepository, router)
        order.verify(accountRepository).getWalletAccount()
        order.verify(router).openGameProduct(game)
        order.verify(reminder).cancel(game)
    }

    @Test
    fun `a link naming another product opens nothing`() = runBlocking<Unit> {
        handle(reminderLink(other))

        verify(reminder, never()).cancel(any())
        verify(accountRepository, never()).getWalletAccount()
        verify(router, never()).openGameProduct(any())
    }

    // A build whose stack cannot be opened has no game, so no link opens one.
    @Test
    fun `a game link opens nothing without a stack`() = runBlocking<Unit> {
        handle(reminderLink(game), handlerOn(stack = null))

        verify(accountRepository, never()).getWalletAccount()
        verify(router, never()).openGameProduct(any())
    }

    @Test
    fun `a failed open leaves the reminder held`() = runBlocking<Unit> {
        doThrow(IllegalStateException("failed to open")).`when`(router).openGameProduct(game)

        val result = handle(reminderLink(game))

        assertTrue(result.isFailure)
        verify(reminder, never()).cancel(game)
    }

    private fun handlerOn(stack: Stack?) = VideoGameDeepLinkHandler(
        coroutineDispatchers = TestCoroutineDispatchers(Dispatchers.Unconfined),
        accountRepository = accountRepository,
        videoGameRouter = router,
        productGameReminder = reminder,
        stack = stack,
    )

    private suspend fun handle(link: Uri, handler: VideoGameDeepLinkHandler = this.handler) =
        coroutineScope { with(ComputationalScope(this)) { handler.handle(link) } }

    private fun reminderLink(productId: ProductId): Uri = mock(Uri::class.java).also {
        whenever(it.pathSegments).thenReturn(listOf("product", productId.value))
    }
}
