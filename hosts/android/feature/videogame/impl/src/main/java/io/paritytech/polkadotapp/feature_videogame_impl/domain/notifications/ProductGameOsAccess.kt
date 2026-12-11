package io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications

// Each ask prompts only while the app is in the foreground. Otherwise notifications and the calendar report what the
// OS already allows, and exact alarms the OS does not allow yet fail with a reason of their own.
// All three are preconditions: a refusal of any leaves no reminder.
interface ProductGameOsAccess {
    suspend fun requestNotifications(): Result<Unit>

    suspend fun requestExactAlarms(): Result<Unit>

    suspend fun requestCalendar(): Result<Unit>
}

/** Which of the three preconditions the OS turned down. */
enum class GameReminderSkipReason {
    NOTIFICATIONS_REFUSED,
    ALARMS_REFUSED,
    ALARM_PROMPT_UNAVAILABLE,
    CALENDAR_REFUSED,
}

// The message is the reason the product receives, and skipReason is which precondition failed.
class ReminderPermissionRefused(
    val skipReason: GameReminderSkipReason,
    message: String,
) : IllegalStateException(message)

fun reminderPermissionRefused(skipReason: GameReminderSkipReason, message: String): Result<Unit> =
    Result.failure(ReminderPermissionRefused(skipReason, message))
