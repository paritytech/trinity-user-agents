package io.paritytech.polkadotapp.feature_products_impl.presentation.deeplink

import android.content.Context
import android.net.Uri
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkStatic
import io.mockk.unmockkStatic
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.deeplink.DeeplinkProcessingOutcome
import io.paritytech.polkadotapp.common.utils.openAppNotificationSettings
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class NotificationSettingsDeepLinkHandlerTest {
    private val context = mockk<Context>()
    private val handler = NotificationSettingsDeepLinkHandler(context)

    @Before
    fun mockContextHelpers() = mockkStatic(CONTEXT_HELPERS)

    @After
    fun restoreContextHelpers() = unmockkStatic(CONTEXT_HELPERS)

    // A player who refused notifications can only turn them back on in the system settings, so the
    // link has to open them.
    @Test
    fun `the notification settings link opens the app notification settings`() = runBlocking {
        withNotificationSettingsOutcome(Result.success(Unit))
        val data = uri("polkadotapp://settings/notifications")

        assertTrue(handler.canHandle(data))
        navigate(data)

        verifyNotificationSettingsOpened(times = 1)
    }

    // Opening the settings runs once the outcome is dispatched, where nothing can catch for it.
    @Test
    fun `notification settings that do not open leave the app running`() = runBlocking {
        withNotificationSettingsOutcome(Result.failure(IllegalStateException("no settings activity")))

        navigate(uri("polkadotapp://settings/notifications"))

        verifyNotificationSettingsOpened(times = 1)
    }

    @Test
    fun `another settings link is left to the other handlers`() = runBlocking {
        assertFalse(handler.canHandle(uri("polkadotapp://settings/other")))
    }

    private suspend fun navigate(data: Uri) {
        val outcome = coroutineScope { with(ComputationalScope(this)) { handler.handle(data) } }
        (outcome.getOrThrow() as DeeplinkProcessingOutcome.Navigate).navigate()
    }

    private fun uri(link: String) = mockk<Uri> {
        every { this@mockk.toString() } returns link
    }

    private fun withNotificationSettingsOutcome(outcome: Result<Unit>) {
        every { context.openAppNotificationSettings() } answers { outcome.getOrThrow() }
    }

    private fun verifyNotificationSettingsOpened(times: Int) {
        verify(exactly = times) { context.openAppNotificationSettings() }
    }

    private companion object {
        const val CONTEXT_HELPERS = "io.paritytech.polkadotapp.common.utils.ContextKt"
    }
}
