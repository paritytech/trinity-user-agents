package io.paritytech.polkadotapp.tools_media_connection_impl.nativeMedia

import android.app.Service
import android.content.Context
import android.content.pm.ServiceInfo
import io.mockk.every
import io.mockk.just
import io.mockk.mockk
import io.mockk.mockkConstructor
import io.mockk.runs
import io.mockk.spyk
import io.mockk.unmockkAll
import io.mockk.verify
import io.mockk.verifyOrder
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test

class NativeMediaServiceTest {
    private val context = mockk<Context>(relaxed = true)
    private val service = spyk(NativeMediaService())

    @Before
    fun setUp() {
        mockkConstructor(NativeMediaNotification::class)
        every { anyConstructed<NativeMediaNotification>().create(any(), any()) } returns mockk()
        every { service.startForeground(any(), any(), any()) } just runs
        every { service.stopForeground(any<Int>()) } just runs
        every { service.stopSelf(any()) } just runs
        MediaServiceLeases.leases.clear()
        service.onCreate()
    }

    @After
    fun tearDown() {
        service.onDestroy()
        MediaServiceLeases.leases.clear()
        unmockkAll()
    }

    // Android kills the app when a service started for the foreground stops without ever being in it.
    @Test
    fun `a call that ended before the service ran still lets it reach the foreground`() {
        service.onStartCommand(null, 0, 1)

        verifyOrder {
            service.startForeground(any(), any(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            service.stopForeground(Service.STOP_FOREGROUND_REMOVE)
            service.stopSelf(1)
        }
    }

    @Test
    fun `the last call stops the service only up to the start it has handled`() {
        MediaServiceLeases.leases["call"] = lease()
        service.onStartCommand(null, 0, 1)
        service.onStartCommand(null, 0, 2)

        MediaServiceLeases.release(context, "call")

        verify(exactly = 1) { service.stopSelf(2) }
        verify(exactly = 0) { context.stopService(any()) }
    }

    @Test
    fun `a refused camera still reaches the foreground before the call ends`() {
        val withCamera = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        val ended = mutableListOf<String>()
        MediaServiceLeases.leases["call"] = MediaServiceLeases.Lease("product.dot", withCamera, { ended += "call" }, {})
        every { service.startForeground(any(), any(), withCamera) } throws SecurityException()

        service.onStartCommand(null, 0, 1)

        assertEquals(listOf("call"), ended)
        verifyOrder {
            service.startForeground(any(), any(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            service.stopSelf(1)
        }
    }

    @Test
    fun `the service outlives one of two calls`() {
        MediaServiceLeases.leases["first"] = lease()
        MediaServiceLeases.leases["second"] = lease()
        service.onStartCommand(null, 0, 1)

        MediaServiceLeases.release(context, "first")

        verify(exactly = 0) { service.stopSelf(any()) }
    }

    private fun lease() =
        MediaServiceLeases.Lease("product.dot", ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK, {}, {})
}
