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
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import uniffi.truapi.HostMediaError

@OptIn(ExperimentalCoroutinesApi::class)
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
    fun `a running call keeps its microphone when another call is refused the camera`() = runTest {
        val ended = mutableListOf<String>()
        MediaServiceLeases.leases["running"] = lease(WITH_MICROPHONE) { ended += "running" }
        every { service.startForeground(any(), any(), WITH_MICROPHONE or WITH_CAMERA) } throws SecurityException()

        val refused = acquiring("joining", lease(WITH_CAMERA) { ended += "joining" })
        service.onStartCommand(null, 0, 1)

        assertTrue(refused.await() is SecurityException)
        assertEquals(emptyList<String>(), ended)
        assertEquals(setOf("running"), MediaServiceLeases.leases.keys)
        verify(exactly = 1) { service.startForeground(any(), any(), WITH_MICROPHONE) }
        verify(exactly = 0) { service.stopSelf(any()) }
    }

    @Test
    fun `a call that is refused the camera goes on without it`() = runTest {
        val running = lease(WITH_MICROPHONE)
        MediaServiceLeases.leases["call"] = running
        every { service.startForeground(any(), any(), WITH_CAMERA) } throws SecurityException()

        val refused = acquiring("call", lease(WITH_CAMERA))
        service.onStartCommand(null, 0, 1)

        assertTrue(refused.await() is SecurityException)
        assertEquals(mapOf("call" to running), MediaServiceLeases.leases.toMap())
    }

    // Android kills the app when the service stops before it was in the foreground.
    @Test
    fun `a refused first call reaches the foreground before the service stops`() = runTest {
        every { service.startForeground(any(), any(), WITH_CAMERA) } throws IllegalStateException()

        val refused = acquiring("call", lease(WITH_CAMERA))
        service.onStartCommand(null, 0, 1)

        assertEquals(HostMediaError.DeviceUnavailable, (refused.await() as MediaDomainFailure).domain)
        verifyOrder {
            service.startForeground(any(), any(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            service.stopSelf(1)
        }
    }

    // Android refuses this to an app in the background, where a Worker places a call.
    @Test
    fun `a start Android refuses fails the call and leaves no lease behind`() = runTest {
        every { context.startForegroundService(any()) } throws IllegalStateException()

        val refused = acquiring("call", lease()).await()

        assertEquals(HostMediaError.DeviceUnavailable, (refused as MediaDomainFailure).domain)
        assertTrue(MediaServiceLeases.leases.isEmpty())
    }

    @Test
    fun `a cancelled start stays a cancellation`() = runTest {
        var failure: Throwable? = null
        val start = launch(UnconfinedTestDispatcher(testScheduler)) {
            failure = runCatching { MediaServiceLeases.acquire(context, "call", lease()) }.exceptionOrNull()
        }

        start.cancel()

        assertTrue(failure is CancellationException)
        assertTrue(MediaServiceLeases.leases.isEmpty())
    }

    @Test
    fun `the service outlives one of two calls`() {
        MediaServiceLeases.leases["first"] = lease()
        MediaServiceLeases.leases["second"] = lease()
        service.onStartCommand(null, 0, 1)

        MediaServiceLeases.release(context, "first")

        verify(exactly = 0) { service.stopSelf(any()) }
    }

    private fun TestScope.acquiring(id: String, lease: MediaServiceLeases.Lease) =
        async(UnconfinedTestDispatcher(testScheduler)) {
            runCatching { MediaServiceLeases.acquire(context, id, lease) }.exceptionOrNull()
        }

    private fun lease(types: Int = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK, stop: () -> Unit = {}) =
        MediaServiceLeases.Lease("product.dot", types, stop, {})

    private companion object {
        const val WITH_CAMERA = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK or ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA
        const val WITH_MICROPHONE =
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
    }
}
