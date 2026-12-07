package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOrigin
import io.paritytech.polkadotapp.common.data.telemetry.baseExtras
import io.paritytech.polkadotapp.common.data.telemetry.baseTags

const val PRODUCT_NOTIFICATION_INTENT_MARKER = "product_notification"
const val PRODUCT_NOTIFICATION_INTENT_PRODUCT_ID = "product_notification_product_id"
const val PRODUCT_NOTIFICATION_INTENT_NOTIFICATION_ID = "product_notification_id"

enum class ProductNotificationStep(val value: String) {
    SCHEDULED("scheduled"),

    // iOS sends this only in the foreground and reports the rest as delivered or gone, so counts differ by host.
    SHOWN("shown"),
    SUPPRESSED("suppressed"),
    CANCELLED("cancelled"),
    TAPPED("tapped"),
    ;

    val eventName: String get() = "host.product_notification.$value"
}

/** Which step of a booking failed. */
enum class NotScheduledReason(val value: String) {
    ID_COLLISION("id_collision"),
    ADD_FAILED("add_failed"),
    STORE_FAILED("store_failed"),
    READ_FAILED("read_failed"),
}

enum class SuppressedReason(val value: String) {
    NOTIFICATIONS_DISABLED("notifications_disabled"),
    CHANNEL_BLOCKED("channel_blocked"),
    BOOKING_MISSING("booking_missing"),
}

/** A step of the trail, which is the host saying what it did rather than that something went wrong. */
internal fun HostEventOrigin.productNotification(
    step: ProductNotificationStep,
    productId: String,
    notificationId: Int?,
    reason: String?,
    scheduledAtMillis: Long?,
    deliveredAtMillis: Long?,
): HostEvent {
    val tags = buildMap {
        putAll(baseTags())
        put("product_notification.product_id", productId)
        reason?.let { put("product_notification.reason", it) }
    }
    val extras = buildMap<String, Any> {
        putAll(baseExtras())
        notificationId?.let { put("product_notification.id", it.toUInt().toLong()) }
        scheduledAtMillis?.let { put("product_notification.scheduled_at_unix_ms", it) }
        deliveredAtMillis?.let { put("product_notification.delivered_at_unix_ms", it) }
    }
    return HostEvent(name = step.eventName, tags = tags, extras = extras, level = HostEventLevel.INFO)
}
