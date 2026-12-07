package io.paritytech.polkadotapp.app.telemetry

import android.content.Intent
import android.util.Log
import io.mockk.mockk
import io.mockk.slot
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOrigin
import io.paritytech.polkadotapp.common.data.telemetry.HostLogSink
import io.paritytech.polkadotapp.common.data.telemetry.baseExtras
import io.paritytech.polkadotapp.common.data.telemetry.baseTags
import io.paritytech.polkadotapp.common.data.telemetry.isFreshNotificationLaunch
import io.sentry.SentryEvent
import io.sentry.SentryLevel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.verifyNoInteractions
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
    fun `captures nothing for a signal the core's marker table keeps on the device`() {
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = sentryCapture,
            logSink = Provider { logSink },
        )

        capture.capture { null }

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
                name = "host.one",
                level = HostEventLevel.WARNING,
                tags = mapOf("host.platform" to "android"),
                extras = mapOf("host.app_build" to 42L),
            )
        }

        verifyNoInteractions(logSink)
        assertEquals("host.one", sentryEvent?.message?.formatted)
        assertEquals(SentryLevel.WARNING, sentryEvent?.level)
        assertEquals("host.telemetry", sentryEvent?.logger)
        assertEquals(listOf("host.one"), sentryEvent?.fingerprints)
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
                name = "host.one",
                level = HostEventLevel.INFO,
                tags = mapOf("host.platform" to "android", "shared.key" to "tag"),
                extras = mapOf("host.app_build" to 42L, "shared.key" to "extra"),
            )
        }

        verifyNoInteractions(sentryCapture)
        val attributes = slot<Map<String, Any>>()
        verify(exactly = 1) { sink.log(Log.INFO, "host.telemetry", "host.one", capture(attributes)) }
        assertEquals(
            mapOf(
                "host.platform" to "android",
                "host.app_build" to 42L,
                "shared.key" to "extra",
                "event.name" to "host.one",
            ),
            attributes.captured,
        )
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

    private fun warning(name: String, tags: Map<String, String>, extras: Map<String, Any>) =
        HostEvent(name = name, level = HostEventLevel.WARNING, tags = tags, extras = extras)

    private fun verifyNothingSentToSentry() {
        verifyNoInteractions(sentryCapture, logSink)
    }
}
