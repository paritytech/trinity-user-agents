package io.paritytech.polkadotapp.feature_products_impl.domain.hostApi

import android.content.Context
import android.net.Uri
import androidx.core.app.NotificationCompat
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.presentation.ActivityIntentProvider
import io.paritytech.polkadotapp.common.presentation.notifications.NotificationPublisher
import io.paritytech.polkadotapp.common.presentation.notifications.PolkadotNotificationChannel
import io.paritytech.polkadotapp.feature_products_impl.domain.notifications.NotificationId
import uniffi.truapi.ProductId
import javax.inject.Inject

class ProductNotificationPublisher @Inject constructor(
    @ApplicationContext context: Context,
    intentProvider: ActivityIntentProvider,
) : NotificationPublisher(context, intentProvider) {
    fun publishNotification(
        notificationId: NotificationId,
        productId: ProductId,
        title: String?,
        text: String,
        deeplink: String?,
    ) {
        val channel = PolkadotNotificationChannel.PRODUCTS
        val notification = NotificationCompat.Builder(appContext, channel.id)
            .setContentTitle(productNotificationTitle(title, productId))
            .setContentText(text)
            .setupDefaultNotification(
                deepLink = deeplink?.let(Uri::parse),
                // Own PendingIntent per notification, so a tap carries this notification's extras.
                contentIntentRequestCode = notificationId.value,
            )
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .build()

        publish(notificationId.value, channel, notification)
    }
}

/** The title a product names, or its id so the notification still says which product sent it. */
internal fun productNotificationTitle(title: String?, productId: ProductId): String = title ?: productId.value
