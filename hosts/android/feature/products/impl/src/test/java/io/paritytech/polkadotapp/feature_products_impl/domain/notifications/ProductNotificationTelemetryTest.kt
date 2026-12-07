@file:OptIn(ExperimentalTime::class)

package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventCapture
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOrigin
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOriginProvider
import io.paritytech.polkadotapp.common.data.telemetry.HostMarkerReporter
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.feature_products_impl.data.scheduledNotification.ScheduledProductNotification
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreAttributeValue
import uniffi.truapi.CoreMarker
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
        every { current() } returns HostEventOrigin(
            appVariant = "nightly",
            appFlavor = "gp",
            nativeAppVersion = "1.2.3",
            platform = "android",
            osVersion = "35",
            appBuild = 42,
        )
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
                marker(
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
            NotScheduledReason.entries.associateWith { reason ->
                marker(
                    "not_scheduled",
                    HostEventLevel.ERROR,
                    tags = mapOf(
                        "product" to "acme.dot",
                        "reason" to reason.value,
                        "error_type" to "java.lang.IllegalStateException",
                    ),
                    extras = mapOf("notification_id" to 7L),
                )
            },
            events,
        )
    }

    @Test
    fun `a key the table does not declare never reaches the event`() {
        // Given the product's own words, which belong in no signal
        val events = mutableListOf<HostEvent>()
        val capture = HostEventCapture { build -> build()?.let { events += it } }
        val reporter = HostMarkerReporter(ProductNotificationMarkerTable(), originProvider, capture)

        // When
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
            listOf(marker("limit_reached", HostEventLevel.WARNING, tags = mapOf("product" to "acme.dot"))),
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
                marker(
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
    fun `a disabled capture never builds the event or asks the table`() {
        // Given
        val telemetry = telemetry(HostEventCapture { })

        // When
        telemetry.shown(product, booking, Instant.fromEpochMilliseconds(DUE))
        telemetry.refused(product, booked = 64)

        // Then
        verify(exactly = 0) { originProvider.current() }
        verify(exactly = 0) { timeProvider.now() }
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
        HostMarkerReporter(ProductNotificationMarkerTable(), originProvider, capture),
    )

    private fun event(step: ProductNotificationStep, tags: Map<String, String>, extras: Map<String, Any>) =
        HostEvent(name = step.eventName, tags = tags, extras = extras, level = HostEventLevel.INFO)

    /**
     * The event the table builds for a product notification signal, spelled out key by key.
     *
     * Every origin key is written here rather than read back from the record, so a key the host stops offering, or
     * one the table never declared, fails the test that asserts it.
     */
    private fun marker(
        name: String,
        level: HostEventLevel,
        tags: Map<String, String>,
        extras: Map<String, Any> = emptyMap(),
    ) = HostEvent(
        name = "truapi.product_notification.$name",
        level = level,
        tags = originTags + tags,
        extras = baseExtras + extras,
    )

    private companion object {
        const val NOW = 1_000_000_000_000L
        const val DUE = 2_000_000_000_000L

        val originTags = mapOf(
            "host.platform" to "android",
            "host.app_variant" to "nightly",
            "host.app_flavor" to "gp",
            "host.native_app_version" to "1.2.3",
            "host.os_version" to "35",
        )
        val productTags = mapOf(
            "host.platform" to "android",
            "host.app_variant" to "nightly",
            "host.app_flavor" to "gp",
            "host.native_app_version" to "1.2.3",
            "product_notification.product_id" to "acme.dot",
        )
        val baseExtras = mapOf<String, Any>("host.app_build" to 42L)
        val bookingExtras = baseExtras + ("product_notification.id" to 7L)
    }
}
