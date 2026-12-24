package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import io.paritytech.polkadotapp.common.data.telemetry.HostMarkerReporter
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreAttributeValue
import uniffi.truapi.CoreMarker
import uniffi.truapi.ProductId
import javax.inject.Inject

/**
 * Reports the two product notification signals the core's marker table names.
 *
 * A booking that was refused or that failed goes out as the table spells it. The steps of a booking
 * that went normally stay on the device, since a signal with no severity can never be named in the
 * table.
 */
class ProductNotificationTelemetry @Inject internal constructor(
    private val markers: HostMarkerReporter,
) {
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
}
