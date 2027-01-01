package io.paritytech.polkadotapp.common.presentation.notification

import androidx.annotation.StringRes
import androidx.compose.runtime.Immutable

@Immutable
sealed interface AppNotification {
    val text: AppNotificationText

    data class Success(override val text: AppNotificationText) : AppNotification
    data class Error(override val text: AppNotificationText) : AppNotification

    // Stays up longer than a confirmation.
    data class Tappable(override val text: AppNotificationText, val onTap: () -> Unit) : AppNotification
}

@Immutable
sealed interface AppNotificationText {
    data class Plain(val text: String) : AppNotificationText
    data class Resource(@param:StringRes val textRes: Int) : AppNotificationText
}
