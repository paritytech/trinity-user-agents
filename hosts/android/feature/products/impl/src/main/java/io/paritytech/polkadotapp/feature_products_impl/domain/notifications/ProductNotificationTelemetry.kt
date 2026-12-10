@file:OptIn(ExperimentalTime::class)

package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import io.paritytech.polkadotapp.common.data.telemetry.HostEventCapture
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOriginProvider
import io.paritytech.polkadotapp.common.data.telemetry.HostMarkerReporter
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_products_impl.data.scheduledNotification.ScheduledProductNotification
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreAttributeValue
import uniffi.truapi.CoreMarker
import uniffi.truapi.ProductId
import javax.inject.Inject
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

/**
 * Records the troubleshooting trail for product notifications, and the two signals the core's marker table names.
 *
 * A booking that was refused or that failed goes out as the table spells it rather than as a step of the trail.
 */
class ProductNotificationTelemetry @Inject internal constructor(
    private val timeProvider: TimeProvider,
    private val originProvider: HostEventOriginProvider,
    private val capture: HostEventCapture,
    private val markers: HostMarkerReporter,
) {
    fun scheduled(notification: ScheduledProductNotification) = report(
        ProductNotificationStep.SCHEDULED,
        notification.productId,
        notification.notificationId,
        scheduledAt = notification.scheduledAt,
    )

    /** The host booked nothing because its own store was already full, holding [booked] of them. */
    fun refused(productId: ProductId, booked: Int) {
        markers.report(
            CoreMarker.PRODUCT_NOTIFICATION_LIMIT_REACHED,
            listOf(
                CoreAttribute("product", CoreAttributeValue.Text(productId.value)),
                CoreAttribute("booked", CoreAttributeValue.Count(booked.coerceAtLeast(0).toULong())),
            ),
        )
    }

    /** The booking did not reach the system and the store together. */
    fun notScheduled(
        productId: ProductId,
        notificationId: NotificationId?,
        reason: NotScheduledReason,
        error: Throwable,
    ) {
        markers.report(
            CoreMarker.PRODUCT_NOTIFICATION_NOT_SCHEDULED,
            buildList {
                add(CoreAttribute("product", CoreAttributeValue.Text(productId.value)))
                add(CoreAttribute("reason", CoreAttributeValue.Text(reason.value)))
                add(CoreAttribute("error_type", CoreAttributeValue.Text(error.javaClass.name)))
                notificationId?.let {
                    add(CoreAttribute("notification_id", CoreAttributeValue.Count(it.value.toUInt().toULong())))
                }
            },
        )
    }

    fun shown(productId: ProductId, notificationId: NotificationId, scheduledAt: Instant?) =
        report(ProductNotificationStep.SHOWN, productId, notificationId, scheduledAt = scheduledAt, delivered = true)

    fun suppressed(
        productId: ProductId,
        notificationId: NotificationId,
        scheduledAt: Instant?,
        reason: SuppressedReason,
    ) = report(
        ProductNotificationStep.SUPPRESSED,
        productId,
        notificationId,
        reason.value,
        scheduledAt = scheduledAt,
        delivered = true,
    )

    fun cancelled(productId: ProductId, notificationId: NotificationId) =
        report(ProductNotificationStep.CANCELLED, productId, notificationId)

    fun tapped(productId: ProductId, notificationId: NotificationId?) =
        report(ProductNotificationStep.TAPPED, productId, notificationId)

    private fun report(
        step: ProductNotificationStep,
        productId: ProductId,
        notificationId: NotificationId?,
        reason: String? = null,
        scheduledAt: Instant? = null,
        delivered: Boolean = false,
    ) {
        runCatching {
            capture.capture {
                originProvider.current().productNotification(
                    step = step,
                    productId = productId.value,
                    notificationId = notificationId?.value,
                    reason = reason,
                    scheduledAtMillis = scheduledAt?.toEpochMilliseconds(),
                    deliveredAtMillis = if (delivered) timeProvider.now().toEpochMilliseconds() else null,
                )
            }
        }.logFailure("Failed to capture product notification event")
    }
}
