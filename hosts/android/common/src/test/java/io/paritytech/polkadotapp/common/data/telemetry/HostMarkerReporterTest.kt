package io.paritytech.polkadotapp.common.data.telemetry

import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreAttributeValue
import uniffi.truapi.CoreMarker

/** The reporter against the core's own table, which is what decides each of these answers. */
class HostMarkerReporterTest {
    private val captured = mutableListOf<HostEvent>()
    private val reporter = HostMarkerReporter(
        HostEventOriginProvider {
            HostEventOrigin(
                appVariant = "nightly",
                appFlavor = "gp",
                nativeAppVersion = "1.2.3",
                platform = "android",
                osVersion = "35",
                appBuild = 42,
            )
        },
        HostEventCapture { build -> build()?.let { captured += it } },
    )

    @Test
    fun `the event carries only the keys the table declares`() {
        // Given the product's own words, which belong in no signal
        reporter.report(
            CoreMarker.PRODUCT_NOTIFICATION_LIMIT_REACHED,
            listOf(
                CoreAttribute("product", CoreAttributeValue.Text("acme.dot")),
                CoreAttribute("deeplink", CoreAttributeValue.Text("acme.dot/game/7")),
                CoreAttribute("text", CoreAttributeValue.Text("your game starts soon")),
            ),
        )

        // Then
        assertEquals(
            listOf(
                HostEvent(
                    name = "truapi.product_notification.limit_reached",
                    level = HostEventLevel.WARNING,
                    tags = ORIGIN_TAGS + ("product" to "acme.dot"),
                    extras = mapOf("host.app_build" to 42L),
                ),
            ),
            captured,
        )
    }

    @Test
    fun `a marker the table keeps on the device becomes no event`() {
        // When
        reporter.report(CoreMarker.CORE_STARTED, emptyList())

        // Then
        assertEquals(emptyList<HostEvent>(), captured)
    }

    @Test
    fun `a count past the signed range lands at the top of it`() {
        // When
        reporter.report(
            CoreMarker.PRODUCT_NOTIFICATION_LIMIT_REACHED,
            listOf(CoreAttribute("booked", CoreAttributeValue.Count(ULong.MAX_VALUE))),
        )

        // Then
        assertEquals(listOf(Long.MAX_VALUE), captured.map { it.extras["booked"] })
    }

    private companion object {
        val ORIGIN_TAGS = mapOf(
            "host.platform" to "android",
            "host.app_variant" to "nightly",
            "host.app_flavor" to "gp",
            "host.native_app_version" to "1.2.3",
            "host.os_version" to "35",
        )
    }
}
