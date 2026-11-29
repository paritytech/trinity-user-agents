package io.paritytech.polkadotapp.feature_videogame_impl.domain.notifications

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.feature_products_api.domain.game.ProductGameReminder
import io.paritytech.polkadotapp.feature_products_api.model.ProductIdSerializer
import io.paritytech.polkadotapp.feature_videogame_impl.VideoGameNotificationPublisher
import io.paritytech.polkadotapp.feature_videogame_impl.data.notifications.VideoGameSettingsPreferences
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.Serializable
import uniffi.truapi.GameReminderPermission
import uniffi.truapi.HostRemindNextGameResponse
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.time.Duration.Companion.seconds

@Serializable
data class ScheduledProductGame(
    @Serializable(with = ProductIdSerializer::class) val productId: ProductId,
    val startsAtMillis: Long,
)

private val PRODUCT_GAME_START_GRACE = 30.seconds

// Live until the grace after its start has run out.
internal fun ScheduledProductGame.isLiveAt(nowMillis: Long) =
    nowMillis - startsAtMillis < PRODUCT_GAME_START_GRACE.inWholeMilliseconds

// Owns the scheduled games: only this class writes them. The alarm receiver reads one to post its
// notification, ProductGameAutoOpener and the pill view model observe them, the boot receiver calls
// restore. The notification is cancelled here on every add and remove, by ProductGameNotificationAutoCanceller
// on foreground, and by its own tap. requestLock is always taken before lock.
@Singleton
class RealProductGameReminder @Inject constructor(
    private val preferences: VideoGameSettingsPreferences,
    private val scheduler: VideoGameReminderScheduler,
    private val notificationPublisher: VideoGameNotificationPublisher,
    private val calendar: ProductGameCalendar,
    private val osAccess: ProductGameOsAccess,
    private val timeProvider: TimeProvider,
    private val telemetry: GameReminderTelemetry,
) : ProductGameReminder {
    private val lock = Mutex()

    // Applies schedules and cancels in call order across their OS prompts; [lock] guards only the
    // scheduled games, so their readers never wait on a prompt.
    private val requestLock = Mutex()

    val scheduled: Flow<List<ScheduledProductGame>> get() = preferences.scheduledProductGamesFlow()

    fun currentlyScheduled(): List<ScheduledProductGame> = preferences.getScheduledProductGames()

    fun scheduledFor(productId: ProductId): ScheduledProductGame? =
        currentlyScheduled().firstOrNull { it.productId == productId }

    override fun scheduledStartFor(productId: ProductId): Long? = scheduledFor(productId)?.startsAtMillis

    override suspend fun schedule(productId: ProductId, startsAtMillis: Long): Result<HostRemindNextGameResponse> =
        requestLock.withLock {
            osAccess.requestNotifications()
                .flatMap { osAccess.requestExactAlarms() }
                .flatMap { refusedUnless(osAccess.requestCalendar(), "calendar access is turned off") }
                .map {
                    lock.withLock { add(ScheduledProductGame(productId, startsAtMillis)) }
                    calendar.addGame(startsAtMillis)
                    EVERY_PERMISSION_GRANTED
                }
                .onFailure {
                    lock.withLock { scheduledFor(productId)?.also(::remove) }
                    telemetry.report(
                        GameReminderEvent.NotScheduled(productId, startsAtMillis, GameReminderSkipReason.NOT_AUTHORIZED),
                    )
                }
        }

    override suspend fun cancel(productId: ProductId) {
        cancelHeld(productId)
    }

    override suspend fun cancelByProduct(productId: ProductId) {
        cancelHeld(productId)?.let { game ->
            telemetry.report(GameReminderEvent.Cancelled(productId, game.startsAtMillis))
        }
    }

    private suspend fun cancelHeld(productId: ProductId): ScheduledProductGame? = requestLock.withLock {
        lock.withLock {
            scheduledFor(productId)?.also(::remove)
        }
    }

    override suspend fun restore() {
        lock.withLock {
            val now = now()
            val (stale, live) = currentlyScheduled().partition { !it.isLiveAt(now) }
            stale.forEach(::remove)
            live.forEach { scheduler.scheduleProductGameStart(it.product(), it.startsAtMillis) }
        }
    }

    // Only if [game] is still scheduled, so a schedule made meanwhile survives.
    suspend fun clear(game: ScheduledProductGame) {
        lock.withLock { if (game in currentlyScheduled()) remove(game) }
    }

    private fun add(game: ScheduledProductGame) {
        save(currentlyScheduled().filterNot { it.productId == game.productId } + game)
        notificationPublisher.cancelProductGameStartsSoonNotification(game.product())
        scheduler.scheduleProductGameStart(game.product(), game.startsAtMillis)
    }

    private fun remove(game: ScheduledProductGame) {
        save(currentlyScheduled() - game)
        scheduler.cancelProductGameStart(game.product())
        notificationPublisher.cancelProductGameStartsSoonNotification(game.product())
    }

    private fun save(games: List<ScheduledProductGame>) =
        preferences.setScheduledProductGames(games.sortedBy { it.startsAtMillis })

    private fun now() = timeProvider.now().toEpochMilliseconds()

    private fun refusedUnless(allowed: Boolean, reason: String): Result<Unit> =
        if (allowed) Result.success(Unit) else Result.failure(IllegalStateException(reason))

    private companion object {
        val EVERY_PERMISSION_GRANTED = HostRemindNextGameResponse(
            alarm = GameReminderPermission.GRANTED,
            notifications = GameReminderPermission.GRANTED,
            calendar = GameReminderPermission.GRANTED,
        )
    }
}

fun ScheduledProductGame.product(): ProductId = productId
