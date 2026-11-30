package io.paritytech.polkadotapp.feature_products_impl.presentation.deeplink

import android.content.Context
import android.net.Uri
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.deeplink.DeepLinkHandler
import io.paritytech.polkadotapp.common.presentation.deeplink.DeeplinkProcessingOutcome
import io.paritytech.polkadotapp.common.utils.openAppNotificationSettings
import timber.log.Timber
import uniffi.truapi.notificationSettingsUrl
import javax.inject.Inject

/**
 * Opens the notification settings the system keeps for the app, from a product's `navigateTo` or
 * from outside the app alike.
 */
internal class NotificationSettingsDeepLinkHandler @Inject constructor(
    @param:ApplicationContext private val context: Context,
) : DeepLinkHandler {
    override suspend fun canHandle(data: Uri): Boolean = data.toString() == notificationSettingsUrl()

    context(scope: ComputationalScope)
    override suspend fun handle(data: Uri): Result<DeeplinkProcessingOutcome> = Result.success(
        DeeplinkProcessingOutcome.Navigate {
            runCatching { context.openAppNotificationSettings() }
                .onFailure { Timber.w(it, "Notification settings did not open") }
        },
    )
}
