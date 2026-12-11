package io.paritytech.polkadotapp.feature_videogame_impl.presentation.notifications

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.activity.result.ActivityResult
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.core.net.toUri
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.common.utils.ActivityResultExecutor
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.canScheduleExactAlarms
import io.paritytech.polkadotapp.common.utils.permissions.ForegroundPrompt
import io.paritytech.polkadotapp.common.utils.permissions.PermissionAsker
import io.paritytech.polkadotapp.common.utils.permissions.PermissionResult
import io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications.GameReminderSkipReason
import io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications.ProductGameOsAccess
import io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications.reminderPermissionRefused
import javax.inject.Inject

// The game product needs no per-product consent, so the reminder asks the OS directly.
class RealProductGameOsAccess @Inject constructor(
    @param:ApplicationContext private val context: Context,
    private val permissionAsker: PermissionAsker,
    private val foregroundPrompt: ForegroundPrompt,
    private val contextManager: ContextManager,
    private val coroutineDispatchers: CoroutineDispatchers,
) : ProductGameOsAccess {
    override suspend fun requestNotifications(): Result<Unit> {
        val allowed = NotificationManagerCompat.from(context).areNotificationsEnabled() ||
            (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && ask(Manifest.permission.POST_NOTIFICATIONS))
        return grantedOr(allowed, GameReminderSkipReason.NOTIFICATIONS_REFUSED, "notifications are not allowed")
    }

    override suspend fun requestExactAlarms(): Result<Unit> =
        if (context.canScheduleExactAlarms()) {
            Result.success(Unit)
        } else {
            exactAlarmAccess(foregroundPrompt.ask { ExactAlarmAccessExecutor(context, contextManager, coroutineDispatchers).execute().getOrNull() })
        }

    // READ as well: deduping an added event queries the calendar.
    override suspend fun requestCalendar(): Result<Unit> = grantedOr(
        ask(Manifest.permission.READ_CALENDAR, Manifest.permission.WRITE_CALENDAR),
        GameReminderSkipReason.CALENDAR_REFUSED,
        "calendar access is turned off",
    )

    private suspend fun ask(vararg permissions: String): Boolean {
        if (permissions.all { ContextCompat.checkSelfPermission(context, it) == PackageManager.PERMISSION_GRANTED }) {
            return true
        }
        return foregroundPrompt.ask { permissionAsker.askPermission(*permissions) == PermissionResult.GRANTED } == true
    }
}

// Null when no prompt was answered: the app was not in the foreground, or its activity closed meanwhile.
internal fun exactAlarmAccess(answer: Boolean?): Result<Unit> = when (answer) {
    true -> Result.success(Unit)
    false -> reminderPermissionRefused(GameReminderSkipReason.ALARMS_REFUSED, "alarms are turned off")
    null -> reminderPermissionRefused(
        GameReminderSkipReason.ALARM_PROMPT_UNAVAILABLE,
        "the app is not open to ask for alarms",
    )
}

private fun grantedOr(allowed: Boolean, skipReason: GameReminderSkipReason, message: String): Result<Unit> =
    if (allowed) Result.success(Unit) else reminderPermissionRefused(skipReason, message)

// The settings screen returns CANCELED whatever the user chose, so the answer is read back from the OS.
private class ExactAlarmAccessExecutor(
    private val context: Context,
    contextManager: ContextManager,
    coroutineDispatchers: CoroutineDispatchers,
) : ActivityResultExecutor<Boolean>(contextManager, coroutineDispatchers) {
    override fun createIntent() =
        Intent(Settings.ACTION_REQUEST_SCHEDULE_EXACT_ALARM, "package:${context.packageName}".toUri())

    override fun handleResult(result: ActivityResult) = Result.success(context.canScheduleExactAlarms())
}
