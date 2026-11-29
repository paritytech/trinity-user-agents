package io.paritytech.polkadotapp.feature_videogame_impl.presentation.notifications

import org.junit.Assert.assertEquals
import org.junit.Test

class ExactAlarmAccessTest {
    @Test
    fun `an unanswered prompt fails with its own reason, not as a refusal`() {
        val reasons = listOf(true, false, null).map { answer -> exactAlarmAccess(answer).exceptionOrNull()?.message }

        assertEquals(listOf(null, "alarms are turned off", "the app is not open to ask for alarms"), reasons)
    }
}
