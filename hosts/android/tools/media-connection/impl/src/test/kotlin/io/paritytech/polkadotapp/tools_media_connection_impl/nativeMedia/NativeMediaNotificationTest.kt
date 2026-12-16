package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkConstructor
import io.mockk.mockkStatic
import io.mockk.unmockkAll
import io.mockk.verify
import org.junit.After
import org.junit.Before
import org.junit.Test
import io.paritytech.polkadotapp.common.R as RCommon

class NativeMediaNotificationTest {
    private val launchIntent = mockk<Intent>()
    private val openApp = mockk<PendingIntent>()
    private val context = mockk<Context>(relaxed = true) {
        every { packageName } returns "app"
        every { getSystemService(NotificationManager::class.java) } returns mockk(relaxed = true)
        every { packageManager.getLaunchIntentForPackage("app") } returns launchIntent
    }

    @Before
    fun setUp() {
        mockkStatic(PendingIntent::class)
        every { PendingIntent.getActivity(context, any(), launchIntent, any()) } returns openApp
        mockkConstructor(Notification.Action.Builder::class)
        every { anyConstructed<Notification.Action.Builder>().build() } returns mockk()
        mockkConstructor(Notification.Builder::class)
        every { anyConstructed<Notification.Builder>().setSmallIcon(any<Int>()) } answers { self as Notification.Builder }
        every { anyConstructed<Notification.Builder>().setContentTitle(any()) } answers { self as Notification.Builder }
        every { anyConstructed<Notification.Builder>().setContentText(any()) } answers { self as Notification.Builder }
        every { anyConstructed<Notification.Builder>().setOngoing(any()) } answers { self as Notification.Builder }
        every { anyConstructed<Notification.Builder>().setContentIntent(any()) } answers { self as Notification.Builder }
        every { anyConstructed<Notification.Builder>().setDeleteIntent(any()) } answers { self as Notification.Builder }
        every { anyConstructed<Notification.Builder>().setCategory(any()) } answers { self as Notification.Builder }
        every { anyConstructed<Notification.Builder>().addAction(any()) } answers { self as Notification.Builder }
        every { anyConstructed<Notification.Builder>().build() } returns mockk()
    }

    @After
    fun tearDown() = unmockkAll()

    @Test
    fun `tapping the notification returns to the app`() {
        create(ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)

        verify { anyConstructed<Notification.Builder>().setContentIntent(openApp) }
    }

    @Test
    fun `stopping the screen is offered only while it is shared`() {
        create(ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
        verify(exactly = 0) { context.getString(RCommon.string.product_call_notification_stop_screen) }

        create(ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        verify(exactly = 1) { context.getString(RCommon.string.product_call_notification_stop_screen) }
    }

    private fun create(types: Int) = NativeMediaNotification(context).create(listOf("product.dot"), types)
}
