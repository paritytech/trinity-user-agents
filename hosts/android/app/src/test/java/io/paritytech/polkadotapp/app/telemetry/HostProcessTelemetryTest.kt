package io.paritytech.polkadotapp.app.telemetry

import io.paritytech.polkadotapp.common.data.telemetry.HostBreadcrumbRecorder
import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOrigin
import io.sentry.SentryEvent
import io.sentry.SentryLevel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.verifyNoInteractions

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
    private val crumbs = mutableListOf<Triple<String, HostEventLevel, Map<String, Any>>>()
    private val breadcrumbs = HostBreadcrumbRecorder { marker, level, attributes ->
        crumbs += Triple(marker, level, attributes)
    }

    @Test
    fun `does not create or capture an event when host telemetry is disabled`() {
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { false },
            sentryCapture = sentryCapture,
            breadcrumbs = breadcrumbs,
        )

        capture.capture { error("event metadata must stay lazy") }

        verifyNoInteractions(sentryCapture)
    }

    @Test
    fun `captures nothing when the event builder answers nothing`() {
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = sentryCapture,
            breadcrumbs = breadcrumbs,
        )

        capture.capture { null }

        verifyNoInteractions(sentryCapture)
    }

    @Test
    fun `captures a warning host event as one Sentry event when host telemetry is enabled`() {
        var sentryEvent: SentryEvent? = null
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = SentryEventCapture { sentryEvent = it },
            breadcrumbs = breadcrumbs,
        )

        capture.capture {
            HostEvent(
                name = "host.one",
                level = HostEventLevel.WARNING,
                tags = mapOf("host.platform" to "android"),
                extras = mapOf("host.app_build" to 42L),
            )
        }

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
            breadcrumbs = breadcrumbs,
        )

        capture.capture {
            HostEvent(name = "host.one", level = HostEventLevel.ERROR, tags = emptyMap(), extras = emptyMap())
        }

        assertEquals(SentryLevel.ERROR, sentryEvent?.level)
    }

    @Test
    fun `one event name is one Sentry group whatever else the event carries`() {
        val fingerprints = mutableListOf<List<String>?>()
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = SentryEventCapture { fingerprints += it.fingerprints },
            breadcrumbs = breadcrumbs,
        )
        val otherBuild = origin.copy(appVariant = "debug", nativeAppVersion = "9.9.9", appBuild = 7L)

        capture.capture { warning(name = "host.one", origin = origin) }
        capture.capture { warning(name = "host.one", origin = otherBuild) }
        capture.capture { warning(name = "host.two", origin = origin) }

        assertEquals(listOf(listOf("host.one"), listOf("host.one"), listOf("host.two")), fingerprints)
    }

    @Test
    fun `a captured host event goes on the trail under its name, level and attributes`() {
        val capture = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = sentryCapture,
            breadcrumbs = breadcrumbs,
        )

        capture.capture {
            HostEvent(
                name = "truapi.product_payment.failed",
                level = HostEventLevel.WARNING,
                tags = mapOf("host.platform" to "android"),
                extras = mapOf("host.app_build" to 42L),
            )
        }

        assertEquals(
            listOf(
                Triple(
                    "truapi.product_payment.failed",
                    HostEventLevel.WARNING,
                    mapOf("host.platform" to "android", "host.app_build" to 42L),
                ),
            ),
            crumbs,
        )
    }

    @Test
    fun `an event nothing captures goes on no trail`() {
        val off = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { false },
            sentryCapture = sentryCapture,
            breadcrumbs = breadcrumbs,
        )
        val on = RealHostEventCapture(
            enabledProvider = HostTelemetryEnabledProvider { true },
            sentryCapture = sentryCapture,
            breadcrumbs = breadcrumbs,
        )

        off.capture { error("event metadata must stay lazy") }
        on.capture { null }

        assertTrue(crumbs.isEmpty())
    }

    private fun warning(name: String, origin: HostEventOrigin) = HostEvent(
        name = name,
        level = HostEventLevel.WARNING,
        tags = mapOf("host.app_variant" to origin.appVariant, "host.native_app_version" to origin.nativeAppVersion),
        extras = mapOf("host.app_build" to origin.appBuild),
    )
}
