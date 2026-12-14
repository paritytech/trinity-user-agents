package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import uniffi.truapi.ProductId

/**
 * Why a product notification was not booked.
 *
 * A wrapper keeps the message of its cause, since the product reads that message.
 */
sealed class ProductPushNotificationException(
    val notificationId: NotificationId?,
    message: String,
    cause: Throwable? = null,
) : Exception(message, cause) {
    /** The host refused the booking because its own store already held [booked] of them. */
    class ScheduleLimitReached(val booked: Int) : ProductPushNotificationException(
        notificationId = null,
        "Schedule limit reached: the host already holds the maximum number of pending scheduled notifications",
    )

    /** A step of the booking failed, which [reason] names. */
    sealed class Failed(
        val reason: NotScheduledReason,
        notificationId: NotificationId?,
        message: String,
        cause: Throwable? = null,
    ) : ProductPushNotificationException(notificationId, message, cause)

    class ReadFailed(cause: Throwable) : Failed(
        NotScheduledReason.READ_FAILED,
        notificationId = null,
        cause.message.orEmpty(),
        cause,
    )

    class IdCollision(productId: ProductId, notificationId: NotificationId) : Failed(
        NotScheduledReason.ID_COLLISION,
        notificationId,
        "NotificationId collision for product ${productId.value}; retry the request",
    )

    class AddFailed(notificationId: NotificationId, cause: Throwable) : Failed(
        NotScheduledReason.ADD_FAILED,
        notificationId,
        cause.message.orEmpty(),
        cause,
    )

    class StoreFailed(notificationId: NotificationId, cause: Throwable) : Failed(
        NotScheduledReason.STORE_FAILED,
        notificationId,
        cause.message.orEmpty(),
        cause,
    )
}
