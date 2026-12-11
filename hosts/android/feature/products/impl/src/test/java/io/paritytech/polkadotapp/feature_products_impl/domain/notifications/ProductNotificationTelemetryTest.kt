package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventCapture
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOriginProvider
import io.paritytech.polkadotapp.common.data.telemetry.HostMarkerReporter
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ProductId

class ProductNotificationTelemetryTest {
    private val product = ProductId.parse("acme.dot").getOrThrow()
    private val booking = NotificationId(7)
    private val originProvider = mockk<HostEventOriginProvider> {
        every { current() } returns testOrigin
    }

    @Test
    fun `a refused booking names the product and how many the store held`() {
        // When
        val events = captured { refused(product, booked = 64) }

        // Then
        assertEquals(
            listOf(
                productNotificationMarker(
                    "limit_reached",
                    HostEventLevel.WARNING,
                    tags = mapOf("product" to "acme.dot"),
                    extras = mapOf("booked" to 64L),
                ),
            ),
            events,
        )
    }

    @Test
    fun `a failed booking is an error naming its step its error and the booking id`() {
        // Given
        val error = IllegalStateException("disk full")

        // When
        val events = NotScheduledReason.entries.associateWith { reason ->
            captured { notScheduled(product, booking, reason, error) }.single()
        }

        // Then
        assertEquals(
            mapOf(
                NotScheduledReason.ID_COLLISION to failed("id_collision"),
                NotScheduledReason.ADD_FAILED to failed("add_failed"),
                NotScheduledReason.STORE_FAILED to failed("store_failed"),
                NotScheduledReason.READ_FAILED to failed("read_failed"),
            ),
            events,
        )
    }

    @Test
    fun `a failure before the booking had an id carries none`() {
        // When
        val events = captured {
            notScheduled(product, notificationId = null, NotScheduledReason.READ_FAILED, IllegalStateException("gone"))
        }

        // Then
        assertEquals(
            listOf(
                productNotificationMarker(
                    "not_scheduled",
                    HostEventLevel.ERROR,
                    tags = mapOf(
                        "product" to "acme.dot",
                        "reason" to "read_failed",
                        "error_type" to "java.lang.IllegalStateException",
                    ),
                ),
            ),
            events,
        )
    }

    @Test
    fun `a negative booking id is sent as the unsigned number the product holds`() {
        // When
        val events = captured {
            notScheduled(product, NotificationId(-7), NotScheduledReason.ADD_FAILED, IllegalStateException("disk full"))
        }

        // Then
        assertEquals(
            listOf(
                productNotificationMarker(
                    "not_scheduled",
                    HostEventLevel.ERROR,
                    tags = mapOf(
                        "product" to "acme.dot",
                        "reason" to "add_failed",
                        "error_type" to "java.lang.IllegalStateException",
                    ),
                    extras = mapOf("notification_id" to 4_294_967_289L),
                ),
            ),
            events,
        )
    }

    @Test
    fun `a disabled capture never builds a marker event`() {
        // Given
        val telemetry = telemetry(HostEventCapture { })

        // When
        telemetry.refused(product, booked = 64)

        // Then
        verify(exactly = 0) { originProvider.current() }
    }

    private fun captured(report: ProductNotificationTelemetry.() -> Unit): List<HostEvent> {
        val events = mutableListOf<HostEvent>()
        telemetry(HostEventCapture { build -> build()?.let { events += it } }).report()
        return events
    }

    private fun telemetry(capture: HostEventCapture) =
        ProductNotificationTelemetry(HostMarkerReporter(originProvider, capture))

    /** The event a booking that failed at [reason] reports, for an IllegalStateException on booking seven. */
    private fun failed(reason: String) = productNotificationMarker(
        "not_scheduled",
        HostEventLevel.ERROR,
        tags = mapOf(
            "product" to "acme.dot",
            "reason" to reason,
            "error_type" to "java.lang.IllegalStateException",
        ),
        extras = mapOf("notification_id" to 7L),
    )
}
