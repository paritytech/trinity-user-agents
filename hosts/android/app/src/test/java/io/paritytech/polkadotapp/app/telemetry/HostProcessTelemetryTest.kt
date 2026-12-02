package io.paritytech.polkadotapp.app.telemetry

import android.content.Intent
import android.util.Log
import io.mockk.mockk
import io.mockk.slot
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.data.telemetry.CriticalIssue
import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventCapture
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOrigin
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOriginProvider
import io.paritytech.polkadotapp.common.data.telemetry.HostLogSink
import io.paritytech.polkadotapp.common.data.telemetry.HostMonotonicTimeProvider
import io.paritytech.polkadotapp.common.data.telemetry.baseExtras
import io.paritytech.polkadotapp.common.data.telemetry.baseTags
import io.paritytech.polkadotapp.common.data.telemetry.isFreshNotificationLaunch
import io.paritytech.polkadotapp.test_shared.any
import io.sentry.SentryEvent
import io.sentry.SentryLevel
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.doThrow
import org.mockito.Mockito.mock
import org.mockito.Mockito.verifyNoInteractions
import java.util.UUID
import javax.inject.Provider

class HostProcessTelemetryTest {
    private val origin = HostEventOrigin(
        appVariant = "nightly",
        appFlavor = "gp",
        nativeAppVersion = "1.2.3",
        platform = "android",
        osVersion = "15",
        appBuild = 42L,
    )
    private val sentryCapture: SentryEventCapture = mock(SentryEventCapture::class.java)
    private val logSink: HostLogSink = mock(HostLogSink::class.java)

    @Test
    fun `captures the process event with the shared host tags when the app initializes`() {
        var captured: HostEvent? = null
        val initializer = initializer(capture = HostEventCapture { captured = it() })

        val result = with(computationalScope()) { initializer.initialize() }

        assertSuccess(result)
        val event = checkNotNull(captured)
        val launchId = event.extras["app.launch_id"] as String
        assertEquals(launchId, UUID.fromString(launchId).toString())
        assertEquals(
            HostEvent(
                name = "host.process.started",
                level = HostEventLevel.INFO,
                tags = mapOf(
                    "host.platform" to "android",
                    "host.app_variant" to "nightly",
                    "host.app_flavor" to "gp",
                    "host.native_app_version" to "1.2.3",
                    "host.os_version" to "15",
                ),
                extras = mapOf(
                    "app.launch_id" to launchId,
                    "event.monotonic_ms" to 1_234L,
                    "host.app_build" to 42L,
                ),
            ),
            event,
        )
    }

    @Test
    fun `keeps process metadata lazy when capture is disabled`() {
        var originRead = false
        var timeRead = false
        val initializer = HostProcessTelemetryInitializer(
            originProvider = HostEventOriginProvider {
                originRead = true
                origin
            },
            timeProvider = HostMonotonicTimeProvider {
                timeRead = true
                1_234L
            },
            capture = HostEventCapture { },
        )

        val result = with(computationalScope()) { initializer.initialize() }

        assertSuccess(result)
        assertFalse(originRead)
        assertFalse(timeRead)
    }

    @Test
    fun `does not create or capture an event when host telemetry is disabled`() {
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { false },
            sentryCapture = sentryCapture,
            logSink = Provider { logSink },
        )

        capture.capture { error("event metadata must stay lazy") }

        verifyNothingSentToSentry()
    }

    @Test
    fun `captures a warning host event as one Sentry event when host telemetry is enabled`() {
        var sentryEvent: SentryEvent? = null
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = SentryEventCapture { sentryEvent = it },
            logSink = Provider { logSink },
        )

        capture.capture {
            HostEvent(
                name = "host.process.started",
                level = HostEventLevel.WARNING,
                tags = mapOf("host.platform" to "android"),
                extras = mapOf("host.app_build" to 42L),
            )
        }

        verifyNoInteractions(logSink)
        assertEquals("host.process.started", sentryEvent?.message?.formatted)
        assertEquals(SentryLevel.WARNING, sentryEvent?.level)
        assertEquals("host.telemetry", sentryEvent?.logger)
        assertEquals(listOf("host.process.started"), sentryEvent?.fingerprints)
        assertEquals("android", sentryEvent?.getTag("host.platform"))
        assertEquals(42L, sentryEvent?.getExtra("host.app_build"))
    }

    @Test
    fun `captures an error host event at error level`() {
        var sentryEvent: SentryEvent? = null
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = SentryEventCapture { sentryEvent = it },
            logSink = Provider { logSink },
        )

        capture.capture {
            HostEvent(name = "host.one", level = HostEventLevel.ERROR, tags = emptyMap(), extras = emptyMap())
        }

        verifyNoInteractions(logSink)
        assertEquals(SentryLevel.ERROR, sentryEvent?.level)
    }

    @Test
    fun `sends an info host event to the host log sink with its tags and extras as attributes`() {
        val sink = mockk<HostLogSink>(relaxed = true)
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = sentryCapture,
            logSink = Provider { sink },
        )

        capture.capture {
            HostEvent(
                name = "host.process.started",
                level = HostEventLevel.INFO,
                tags = mapOf("host.platform" to "android", "shared.key" to "tag"),
                extras = mapOf("host.app_build" to 42L, "shared.key" to "extra"),
            )
        }

        verifyNoInteractions(sentryCapture)
        val attributes = slot<Map<String, Any>>()
        verify(exactly = 1) { sink.log(Log.INFO, "host.telemetry", "host.process.started", capture(attributes)) }
        assertEquals(
            mapOf(
                "host.platform" to "android",
                "host.app_build" to 42L,
                "shared.key" to "extra",
                "event.name" to "host.process.started",
            ),
            attributes.captured,
        )
    }

    @Test
    fun `captures an issue as one error event grouped on its flow and kind`() {
        var sentryEvent: SentryEvent? = null
        val capture = RealCriticalIssueCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            originProvider = HostEventOriginProvider { origin },
            sentryCapture = SentryEventCapture { sentryEvent = it },
        )

        capture.capture(
            CriticalIssue(flow = "product-notification", kind = "add-failed", error = SecurityException("alarms off")),
        )

        val event = checkNotNull(sentryEvent)
        assertEquals(
            listOf(
                "product-notification.add-failed",
                SentryLevel.ERROR,
                "host.telemetry",
                listOf("product-notification", "add-failed"),
                mapOf(
                    "host.platform" to "android",
                    "host.app_variant" to "nightly",
                    "host.app_flavor" to "gp",
                    "host.native_app_version" to "1.2.3",
                    "host.os_version" to "15",
                    "flow" to "product-notification",
                    "kind" to "add-failed",
                    "errorType" to "java.lang.SecurityException",
                ),
                mapOf<String, Any>("host.app_build" to 42L),
            ),
            listOf(event.message?.formatted, event.level, event.logger, event.fingerprints, event.tags, event.extras),
        )
    }

    @Test
    fun `an issue without an error carries no error type`() {
        var sentryEvent: SentryEvent? = null
        val capture = RealCriticalIssueCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            originProvider = HostEventOriginProvider { origin },
            sentryCapture = SentryEventCapture { sentryEvent = it },
        )

        capture.capture(CriticalIssue(flow = "product-notification", kind = "store-failed", error = null))

        assertEquals(
            mapOf(
                "host.platform" to "android",
                "host.app_variant" to "nightly",
                "host.app_flavor" to "gp",
                "host.native_app_version" to "1.2.3",
                "host.os_version" to "15",
                "flow" to "product-notification",
                "kind" to "store-failed",
            ),
            sentryEvent?.tags,
        )
    }

    @Test
    fun `does not read the origin or capture an issue when host telemetry is disabled`() {
        val capture = RealCriticalIssueCapture(
            enabledProvider = HostTelemetryEnabledProvider { false },
            originProvider = HostEventOriginProvider { error("origin must stay unread") },
            sentryCapture = sentryCapture,
        )

        capture.capture(CriticalIssue(flow = "product-notification", kind = "add-failed", error = null))

        verifyNothingSentToSentry()
    }

    @Test
    fun `one event name is one Sentry group whatever else the event carries`() {
        val fingerprints = mutableListOf<List<String>?>()
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = SentryEventCapture { fingerprints += it.fingerprints },
            logSink = Provider { logSink },
        )
        val otherBuild = origin.copy(appVariant = "debug", nativeAppVersion = "9.9.9", appBuild = 7L)

        capture.capture { warning(name = "host.one", tags = origin.baseTags(), extras = origin.baseExtras()) }
        capture.capture { warning(name = "host.one", tags = otherBuild.baseTags(), extras = otherBuild.baseExtras()) }
        capture.capture { warning(name = "host.two", tags = emptyMap(), extras = emptyMap()) }

        assertEquals(listOf(listOf("host.one"), listOf("host.one"), listOf("host.two")), fingerprints)
    }

    @Test
    fun `records a product notification tap only on a fresh launch`() {
        assertTrue(isFreshNotificationLaunch(isRestored = false, intentFlags = Intent.FLAG_ACTIVITY_NEW_TASK))
        assertFalse(isFreshNotificationLaunch(isRestored = true, intentFlags = 0))
        assertFalse(
            isFreshNotificationLaunch(
                isRestored = false,
                intentFlags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY,
            )
        )
    }

    @Test
    fun `returns the capture failure when capture throws`() {
        val error = IllegalStateException("Sentry unavailable")
        val capture = mock(HostEventCapture::class.java)
        doThrow(error).`when`(capture).capture(any())
        val initializer = initializer(capture)

        val result = with(computationalScope()) { initializer.initialize() }

        assertSame(error, result.exceptionOrNull())
    }

    private fun initializer(capture: HostEventCapture) = HostProcessTelemetryInitializer(
        originProvider = HostEventOriginProvider { origin },
        timeProvider = HostMonotonicTimeProvider { 1_234L },
        capture = capture,
    )

    private fun computationalScope() = ComputationalScope(CoroutineScope(Dispatchers.Unconfined))

    private fun warning(name: String, tags: Map<String, String>, extras: Map<String, Any>) =
        HostEvent(name = name, level = HostEventLevel.WARNING, tags = tags, extras = extras)

    private fun verifyNothingSentToSentry() {
        verifyNoInteractions(sentryCapture, logSink)
    }

    private fun assertSuccess(result: Result<*>) {
        assertTrue("expected Result.success but was ${result.exceptionOrNull()}", result.isSuccess)
    }
}
