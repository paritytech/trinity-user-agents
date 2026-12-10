package io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications

import io.mockk.clearMocks
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.coVerifySequence
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.feature_videogame_impl.VideoGameNotificationPublisher
import io.paritytech.polkadotapp.feature_videogame_impl.data.notifications.VideoGameSettingsPreferences
import io.paritytech.polkadotapp.test_shared.FakeTimeProvider
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.GameReminderPermission
import uniffi.truapi.HostRemindNextGameResponse
import uniffi.truapi.ProductId
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.minutes

class RealProductGameReminderTest {
    private val scheduler: VideoGameReminderScheduler = mockk(relaxUnitFun = true)
    private val publisher: VideoGameNotificationPublisher = mockk(relaxUnitFun = true)
    private val calendar: ProductGameCalendar = mockk(relaxUnitFun = true)
    private val telemetry: GameReminderTelemetry = mockk(relaxUnitFun = true)

    private var notificationsAllowed = false
    private var exactAlarmsAllowed = false
    private var calendarAllowed = false

    // Answers only the next notifications ask, once completed.
    private var pendingNotificationsAnswer: CompletableDeferred<Boolean>? = null

    private val osAccess: ProductGameOsAccess = mockk {
        coEvery { requestNotifications() } coAnswers {
            val pending = pendingNotificationsAnswer.also { pendingNotificationsAnswer = null }
            val allowed = pending?.await() ?: notificationsAllowed
            grantedOr(allowed, GameReminderSkipReason.NOTIFICATIONS_REFUSED, "notifications are not allowed")
        }
        coEvery { requestExactAlarms() } answers {
            grantedOr(exactAlarmsAllowed, GameReminderSkipReason.ALARMS_REFUSED, "alarms are turned off")
        }
        coEvery { requestCalendar() } answers {
            grantedOr(calendarAllowed, GameReminderSkipReason.CALENDAR_REFUSED, "calendar access is turned off")
        }
    }

    private val reminder = RealProductGameReminder(
        VideoGameSettingsPreferences(MapPreferences()),
        scheduler,
        publisher,
        calendar,
        osAccess,
        FakeTimeProvider { NOW },
        telemetry,
    )

    private val game = ProductId.parse("game.dot").getOrThrow()
    private val other = ProductId.parse("acme.dot").getOrThrow()

    @Test
    fun `schedule stores the game, arms its alarm and drops a posted notification`() = runTest {
        withOsAllowing(notifications = true, calendar = true)

        val result = reminder.schedule(game, START)

        assertEquals(Result.success(EVERY_PERMISSION_GRANTED), result)
        assertEquals(listOf(ScheduledProductGame(game, START)), reminder.currentlyScheduled())
        verify { scheduler.scheduleProductGameStart(game, START) }
        verify { publisher.cancelProductGameStartsSoonNotification(game) }
    }

    @Test
    fun `fails and stores nothing when notifications are refused`() = runTest {
        withOsAllowing(notifications = false, calendar = true)

        val result = reminder.schedule(game, START)

        assertTrue(result.isFailure)
        assertTrue(reminder.currentlyScheduled().isEmpty())
        coVerifySequence { osAccess.requestNotifications() }
        verifyReported(GameReminderEvent.NotScheduled(game, START, GameReminderSkipReason.NOTIFICATIONS_REFUSED))
        verify(exactly = 0) { scheduler.scheduleProductGameStart(game, START) }
        coVerify(exactly = 0) { calendar.addGame(any()) }
    }

    @Test
    fun `each product has its own scheduled game, soonest first`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(game, START + 1)
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(other, START)

        assertEquals(
            listOf(ScheduledProductGame(other, START), ScheduledProductGame(game, START + 1)),
            reminder.currentlyScheduled(),
        )
        verify { scheduler.scheduleProductGameStart(game, START + 1) }
        verify { scheduler.scheduleProductGameStart(other, START) }
    }

    @Test
    fun `a product replaces its own scheduled game`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(game, START)
        withOsAllowing(notifications = true, calendar = true)

        reminder.schedule(game, START + 1)

        assertEquals(listOf(ScheduledProductGame(game, START + 1)), reminder.currentlyScheduled())
    }

    @Test
    fun `asks for calendar access and adds an event for a game twenty minutes away`() = runTest {
        withOsAllowing(notifications = true, calendar = true)

        val result = reminder.schedule(game, SHORT_LEAD_START)

        assertEquals(Result.success(EVERY_PERMISSION_GRANTED), result)
        coVerifySequence {
            osAccess.requestNotifications()
            osAccess.requestExactAlarms()
            osAccess.requestCalendar()
        }
        coVerify(exactly = 1) { calendar.addGame(SHORT_LEAD_START) }
    }

    @Test
    fun `fails and stores nothing when calendar access is refused`() = runTest {
        withOsAllowing(notifications = true, calendar = false)

        val result = reminder.schedule(game, SHORT_LEAD_START)

        assertEquals("calendar access is turned off", result.exceptionOrNull()?.message)
        assertTrue(reminder.currentlyScheduled().isEmpty())
        verifyReported(GameReminderEvent.NotScheduled(game, SHORT_LEAD_START, GameReminderSkipReason.CALENDAR_REFUSED))
        verify(exactly = 0) { scheduler.scheduleProductGameStart(any(), any()) }
        coVerify(exactly = 0) { calendar.addGame(any()) }
    }

    @Test
    fun `fails and stores nothing when exact alarms are refused, without asking for the calendar`() = runTest {
        withOsAllowing(notifications = true, calendar = true, exactAlarms = false)

        val result = reminder.schedule(game, START)

        assertEquals("alarms are turned off", result.exceptionOrNull()?.message)
        assertTrue(reminder.currentlyScheduled().isEmpty())
        coVerifySequence {
            osAccess.requestNotifications()
            osAccess.requestExactAlarms()
        }
        verifyReported(GameReminderEvent.NotScheduled(game, START, GameReminderSkipReason.ALARMS_REFUSED))
        verify(exactly = 0) { scheduler.scheduleProductGameStart(any(), any()) }
        coVerify(exactly = 0) { calendar.addGame(any()) }
    }

    @Test
    fun `a refused reschedule drops the reminder the product held`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(game, START)
        withOsAllowing(notifications = true, calendar = false)

        val result = reminder.schedule(game, START + 1)

        assertEquals("calendar access is turned off", result.exceptionOrNull()?.message)
        assertTrue(reminder.currentlyScheduled().isEmpty())
        verify { scheduler.cancelProductGameStart(game) }
    }

    @Test
    fun `a cancel made while a schedule waits on a prompt applies after it`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        val notificationsAnswer = withPendingNotificationsPrompt()

        launch { reminder.schedule(game, START) }
        testScheduler.runCurrent()
        launch { reminder.cancel(game) }
        testScheduler.runCurrent()
        notificationsAnswer.complete(true)
        testScheduler.advanceUntilIdle()

        assertTrue(reminder.currentlyScheduled().isEmpty())
        verify { scheduler.cancelProductGameStart(game) }
    }

    @Test
    fun `two schedules apply in call order when the first waits on a prompt`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        val notificationsAnswer = withPendingNotificationsPrompt()

        launch { reminder.schedule(game, START) }
        testScheduler.runCurrent()
        launch { reminder.schedule(game, START + 1) }
        testScheduler.runCurrent()
        notificationsAnswer.complete(true)
        testScheduler.advanceUntilIdle()

        assertEquals(listOf(ScheduledProductGame(game, START + 1)), reminder.currentlyScheduled())
    }

    @Test
    fun `clearing a game does not wait on a pending prompt`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(game, START)
        val notificationsAnswer = withPendingNotificationsPrompt()

        launch { reminder.schedule(other, START) }
        testScheduler.runCurrent()
        reminder.clear(ScheduledProductGame(game, START))

        assertTrue(reminder.currentlyScheduled().isEmpty())
        notificationsAnswer.complete(true)
    }

    @Test
    fun `a cancel drops only that product's game, alarm and notification`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(game, START)
        reminder.schedule(other, START + 1)

        reminder.cancel(other)
        assertEquals(listOf(ScheduledProductGame(game, START)), reminder.currentlyScheduled())
        verify { scheduler.cancelProductGameStart(other) }
        verify(exactly = 2) { publisher.cancelProductGameStartsSoonNotification(other) }
        verify(exactly = 0) { scheduler.cancelProductGameStart(game) }
        verify(exactly = 1) { publisher.cancelProductGameStartsSoonNotification(game) }

        reminder.cancel(game)

        assertTrue(reminder.currentlyScheduled().isEmpty())
        verify { scheduler.cancelProductGameStart(game) }
        verify(exactly = 2) { publisher.cancelProductGameStartsSoonNotification(game) }
    }

    @Test
    fun `a product cancellation reports the cancelled game with its start`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(game, START)

        reminder.cancelByProduct(game)

        verifyReported(GameReminderEvent.Cancelled(game, START))
    }

    @Test
    fun `a product cancellation with nothing scheduled reports nothing`() = runTest {
        reminder.cancelByProduct(game)

        verifyNothingReported()
    }

    @Test
    fun `a host cancellation is not reported as a product cancellation`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(game, START)

        reminder.cancel(game)

        assertTrue(reminder.currentlyScheduled().isEmpty())
        verifyNothingReported()
    }

    @Test
    fun `clear leaves a newer schedule alone`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(game, START)
        val opened = ScheduledProductGame(game, START)
        reminder.schedule(game, START + 1)

        reminder.clear(opened)

        assertEquals(listOf(ScheduledProductGame(game, START + 1)), reminder.currentlyScheduled())
    }

    @Test
    fun `restore re-arms games whose start is ahead and drops those past the grace`() = runTest {
        withOsAllowing(notifications = true, calendar = true)
        reminder.schedule(game, START)
        reminder.schedule(other, NOW - 30_000)
        clearMocks(scheduler, answers = false)

        reminder.restore()

        verify { scheduler.scheduleProductGameStart(game, START) }
        verify { scheduler.cancelProductGameStart(other) }
        assertEquals(listOf(ScheduledProductGame(game, START)), reminder.currentlyScheduled())
        assertNull(reminder.scheduledFor(other))
    }

    @Test
    fun `a game stays live until the grace after its start has run out`() = runTest {
        assertTrue(ScheduledProductGame(game, NOW - 29_999).isLiveAt(NOW))
        assertTrue(!ScheduledProductGame(game, NOW - 30_000).isLiveAt(NOW))
    }

    private fun withOsAllowing(notifications: Boolean, calendar: Boolean, exactAlarms: Boolean = true) {
        notificationsAllowed = notifications
        exactAlarmsAllowed = exactAlarms
        calendarAllowed = calendar
    }

    private fun grantedOr(allowed: Boolean, skipReason: GameReminderSkipReason, message: String) =
        if (allowed) Result.success(Unit) else reminderPermissionRefused(skipReason, message)

    private fun withPendingNotificationsPrompt() =
        CompletableDeferred<Boolean>().also { pendingNotificationsAnswer = it }

    private fun verifyReported(event: GameReminderEvent) {
        verify { telemetry.report(event) }
    }

    private fun verifyNothingReported() {
        verify(exactly = 0) { telemetry.report(any()) }
    }

    private companion object {
        const val NOW = 1_000_000_000_000L
        val START = NOW + 2.hours.inWholeMilliseconds
        val SHORT_LEAD_START = NOW + 20.minutes.inWholeMilliseconds
        val EVERY_PERMISSION_GRANTED = HostRemindNextGameResponse(
            alarm = GameReminderPermission.GRANTED,
            notifications = GameReminderPermission.GRANTED,
            calendar = GameReminderPermission.GRANTED,
        )
    }
}

private class MapPreferences : Preferences by mockk() {
    private val values = mutableMapOf<String, String>()

    override fun getString(field: String): String? = values[field]

    override fun putString(field: String, value: String?) {
        if (value == null) values.remove(field) else values[field] = value
    }
}
