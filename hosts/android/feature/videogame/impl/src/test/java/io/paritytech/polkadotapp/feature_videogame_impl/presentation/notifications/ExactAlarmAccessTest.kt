package io.paritytech.polkadotapp.feature_videogame_impl.presentation.notifications

import io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications.GameReminderSkipReason
import io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications.ReminderPermissionRefused
import org.junit.Assert.assertEquals
import org.junit.Test

class ExactAlarmAccessTest {
    @Test
    fun `an unanswered prompt fails with its own reason, not as a refusal`() {
        val refusals = listOf(true, false, null).map { answer ->
            (exactAlarmAccess(answer).exceptionOrNull() as? ReminderPermissionRefused)?.let { it.skipReason to it.message }
        }

        assertEquals(
            listOf(
                null,
                GameReminderSkipReason.ALARMS_REFUSED to "alarms are turned off",
                GameReminderSkipReason.ALARM_PROMPT_UNAVAILABLE to "the app is not open to ask for alarms",
            ),
            refusals,
        )
    }
}
