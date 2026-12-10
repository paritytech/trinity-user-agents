@file:OptIn(ExperimentalTime::class)

package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventCapture
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOriginProvider
import io.paritytech.polkadotapp.common.data.telemetry.HostMarkerReporter
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.feature_products_impl.data.scheduledNotification.ScheduledProductNotification
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ProductId
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

class ProductNotificationTelemetryTest {
    private val product = ProductId.parse("acme.dot").getOrThrow()
    private val booking = NotificationId(7)
    private val timeProvider = mockk<TimeProvider> {
        every { now() } returns Instant.fromEpochMilliseconds(NOW)
    }
    private val originProvider = mockk<HostEventOriginProvider> {
        every { current() } returns testOrigin
    }

    @Test
    fun `scheduled carries the booking id and the due time`() {
        // Given
        val notification = ScheduledProductNotification(
            productId = product,
            notificationId = booking,
            title = null,
            text = "hello",
            deeplink = "polkadot://secret",
            scheduledAt = Instant.fromEpochMilliseconds(DUE),
        )

        // When
        val events = captured { scheduled(notification) }

        // Then
        assertEquals(
            listOf(
                event(
                    ProductNotificationStep.SCHEDULED,
                    tags = productTags,
                    extras = bookingExtras + ("product_notification.scheduled_at_unix_ms" to DUE),
                ),
            ),
            events,
        )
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
    fun `suppressed is info`() {
        // When
        val events = captured {
            SuppressedReason.entries.forEach { reason -> suppressed(product, booking, scheduledAt = null, reason) }
        }

        // Then
        assertEquals(List(SuppressedReason.entries.size) { HostEventLevel.INFO }, events.map { it.level })
    }

    @Test
    fun `shown carries the due time and the fire time`() {
        // When
        val events = captured { shown(product, booking, Instant.fromEpochMilliseconds(DUE)) }

        // Then
        assertEquals(
            listOf(
                event(
                    ProductNotificationStep.SHOWN,
                    tags = productTags,
                    extras = bookingExtras + mapOf(
                        "product_notification.scheduled_at_unix_ms" to DUE,
                        "product_notification.delivered_at_unix_ms" to NOW,
                    ),
                ),
            ),
            events,
        )
    }

    @Test
    fun `suppressed carries the reason`() {
        // When
        val events = captured {
            suppressed(product, booking, scheduledAt = null, SuppressedReason.NOTIFICATIONS_DISABLED)
        }

        // Then
        assertEquals(
            listOf(
                event(
                    ProductNotificationStep.SUPPRESSED,
                    tags = productTags + ("product_notification.reason" to "notifications_disabled"),
                    extras = bookingExtras + ("product_notification.delivered_at_unix_ms" to NOW),
                ),
            ),
            events,
        )
    }

    @Test
    fun `cancelled carries only the product and the id`() {
        // When
        val events = captured { cancelled(product, booking) }

        // Then
        assertEquals(listOf(event(ProductNotificationStep.CANCELLED, productTags, bookingExtras)), events)
    }

    @Test
    fun `tapped carries the id when the intent had one`() {
        // When
        val events = captured {
            tapped(product, booking)
            tapped(product, notificationId = null)
        }

        // Then
        assertEquals(
            listOf(
                event(ProductNotificationStep.TAPPED, tags = productTags, extras = bookingExtras),
                event(ProductNotificationStep.TAPPED, tags = productTags, extras = baseExtras),
            ),
            events,
        )
    }

    @Test
    fun `a negative booking id is sent as the unsigned number the product holds`() {
        // When
        val events = captured { cancelled(product, NotificationId(-7)) }

        // Then
        assertEquals(
            listOf(
                event(
                    ProductNotificationStep.CANCELLED,
                    productTags,
                    baseExtras + ("product_notification.id" to 4_294_967_289L),
                ),
            ),
            events,
        )
    }

    @Test
    fun `the step names are the ones the Sentry query reads`() {
        // Then
        assertEquals(
            listOf(
                "host.product_notification.scheduled",
                "host.product_notification.shown",
                "host.product_notification.suppressed",
                "host.product_notification.cancelled",
                "host.product_notification.tapped",
            ),
            ProductNotificationStep.entries.map { it.eventName },
        )
    }

    @Test
    fun `a disabled capture never builds a step event`() {
        // Given
        val telemetry = telemetry(HostEventCapture { })

        // When
        telemetry.shown(product, booking, Instant.fromEpochMilliseconds(DUE))

        // Then
        verify(exactly = 0) { timeProvider.now() }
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

    private fun telemetry(capture: HostEventCapture) = ProductNotificationTelemetry(
        timeProvider,
        originProvider,
        capture,
        HostMarkerReporter(originProvider, capture),
    )

    private fun event(step: ProductNotificationStep, tags: Map<String, String>, extras: Map<String, Any>) =
        HostEvent(name = step.eventName, tags = tags, extras = extras, level = HostEventLevel.INFO)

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

    private companion object {
        const val NOW = 1_000_000_000_000L
        const val DUE = 2_000_000_000_000L

        val bookingExtras = baseExtras + ("product_notification.id" to 7L)
    }
}
