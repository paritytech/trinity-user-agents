package io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications

import io.paritytech.polkadotapp.test_shared.FakeTimeProvider
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.whenever
import org.junit.Assert.assertThrows
import org.junit.Test
import org.mockito.Mockito.anyBoolean
import org.mockito.Mockito.anyLong
import org.mockito.Mockito.doThrow
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.verify
import uniffi.truapi.ProductId

class RealVideoGameReminderSchedulerTest {
    private val alarms: GameReminderAlarms = mock(GameReminderAlarms::class.java)

    private val scheduler = RealVideoGameReminderScheduler(alarms, FakeTimeProvider { NOW })

    private val game = ProductId.parse("game.dot").getOrThrow()

    @Test
    fun `an exact alarm is set when the OS allows one`() {
        withExactAlarms(allowed = true)

        scheduler.scheduleProductGameStart(game, START)

        verify(alarms).set(game, START, exact = true)
    }

    @Test
    fun `without exact alarms the reminder is set inexactly`() {
        withExactAlarms(allowed = false)

        scheduler.scheduleProductGameStart(game, START)

        verify(alarms).set(game, START, exact = false)
    }

    @Test
    fun `a start already past cancels the alarm and sets none`() {
        scheduler.scheduleProductGameStart(game, NOW)

        verify(alarms).cancel(game)
        verify(alarms, never()).set(any(), anyLong(), anyBoolean())
    }

    @Test
    fun `an alarm the OS refuses is thrown`() {
        withExactAlarms(allowed = true)
        doThrow(SecurityException("revoked")).`when`(alarms).set(game, START, exact = true)

        assertThrows(SecurityException::class.java) { scheduler.scheduleProductGameStart(game, START) }
    }

    private fun withExactAlarms(allowed: Boolean) {
        whenever(alarms.canRingExactly()).thenReturn(allowed)
    }

    private companion object {
        const val NOW = 1_000_000_000_000L
        const val START = NOW + 60_000
    }
}
