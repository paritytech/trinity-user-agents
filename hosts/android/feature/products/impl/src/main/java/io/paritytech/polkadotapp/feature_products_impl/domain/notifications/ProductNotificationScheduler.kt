@file:OptIn(ExperimentalTime::class)

package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapError
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_products_impl.data.scheduledNotification.ScheduledProductNotification
import io.paritytech.polkadotapp.feature_products_impl.data.scheduledNotification.ScheduledProductNotificationRepository
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.time.ExperimentalTime
import kotlin.time.Instant

interface ProductNotificationScheduler {
    suspend fun schedule(
        productId: ProductId,
        title: String?,
        text: String,
        deeplink: String?,
        scheduledAt: Instant,
    ): Result<NotificationId>

    suspend fun cancel(productId: ProductId, notificationId: NotificationId): Result<Unit>

    suspend fun cancelAllForProduct(productId: ProductId): Result<Unit>

    suspend fun restoreAll(): Result<Unit>
}

@Singleton
class RealProductNotificationScheduler @Inject constructor(
    @param:ApplicationContext private val appContext: Context,
    private val repository: ScheduledProductNotificationRepository,
    private val telemetry: ProductNotificationTelemetry,
) : ProductNotificationScheduler {
    private companion object {
        const val GLOBAL_SCHEDULE_CAPACITY = 64
    }

    private val alarmManager = appContext.getSystemService(AlarmManager::class.java)

    override suspend fun schedule(
        productId: ProductId,
        title: String?,
        text: String,
        deeplink: String?,
        scheduledAt: Instant,
    ): Result<NotificationId> =
        book(productId, title, text, deeplink, scheduledAt)
            .onFailure { error ->
                when (error) {
                    is ProductPushNotificationException.ScheduleLimitReached ->
                        telemetry.refused(productId, error.booked)
                    is ProductPushNotificationException.Failed ->
                        telemetry.notScheduled(productId, error.notificationId, error.reason, error.cause ?: error)
                    else -> Unit
                }
            }
            .logFailure("Failed to schedule product notification")

    override suspend fun cancel(productId: ProductId, notificationId: NotificationId): Result<Unit> = runCancellableCatching {
        alarmManager.cancel(buildAlarmPendingIntent(productId, notificationId))
        if (repository.delete(productId, notificationId)) telemetry.cancelled(productId, notificationId)
    }

    override suspend fun cancelAllForProduct(productId: ProductId): Result<Unit> = runCancellableCatching {
        val pending = repository.getAll().filter { it.productId == productId }
        pending.forEach { row ->
            alarmManager.cancel(buildAlarmPendingIntent(row.productId, row.notificationId))
        }
        repository.deleteAllByProduct(productId)
        pending.forEach { row -> telemetry.cancelled(row.productId, row.notificationId) }
    }

    override suspend fun restoreAll(): Result<Unit> = runCancellableCatching {
        repository.getAll().forEach { row ->
            registerAlarm(row).onFailure { error ->
                telemetry.notScheduled(row.productId, row.notificationId, NotScheduledReason.ADD_FAILED, error)
            }
        }
    }.logFailure("Failed to restore product notifications")

    private suspend fun book(
        productId: ProductId,
        title: String?,
        text: String,
        deeplink: String?,
        scheduledAt: Instant,
    ): Result<NotificationId> {
        val bookedCount = readBookings { repository.countAll() }.getOrElse { return Result.failure(it) }
        if (bookedCount >= GLOBAL_SCHEDULE_CAPACITY) {
            return Result.failure(ProductPushNotificationException.ScheduleLimitReached(bookedCount))
        }

        val notificationId = NotificationId.generate(productId)
        val idTaken = readBookings { repository.exists(productId, notificationId) }
            .getOrElse { return Result.failure(it) }
        if (idTaken) {
            return Result.failure(ProductPushNotificationException.IdCollision(productId, notificationId))
        }

        val scheduled = ScheduledProductNotification(
            productId = productId,
            notificationId = notificationId,
            title = title,
            text = text,
            deeplink = deeplink,
            scheduledAt = scheduledAt,
        )
        return registerAlarm(scheduled)
            .mapError { ProductPushNotificationException.AddFailed(notificationId, it) }
            .flatMap {
                runCancellableCatching { repository.insert(scheduled) }
                    .mapError { ProductPushNotificationException.StoreFailed(notificationId, it) }
            }
            .map {
                telemetry.scheduled(scheduled)
                notificationId
            }
    }

    private suspend fun <T> readBookings(read: suspend () -> T): Result<T> =
        runCancellableCatching { read() }.mapError(ProductPushNotificationException::ReadFailed)

    private fun registerAlarm(notification: ScheduledProductNotification): Result<Unit> {
        val pendingIntent = buildAlarmPendingIntent(notification.productId, notification.notificationId)

        return runCatching {
            alarmManager.setAndAllowWhileIdle(
                AlarmManager.RTC_WAKEUP,
                notification.scheduledAt.toEpochMilliseconds(),
                pendingIntent,
            )
        }
    }

    private fun buildAlarmPendingIntent(
        productId: ProductId,
        notificationId: NotificationId,
    ): PendingIntent {
        val intent = Intent(appContext, ProductNotificationReminderBroadcastReceiver::class.java).apply {
            action = ProductNotificationReminderBroadcastReceiver.ACTION_POST_PRODUCT_NOTIFICATION
            putExtra(ProductNotificationReminderBroadcastReceiver.EXTRA_PRODUCT_ID, productId.value)
            putExtra(ProductNotificationReminderBroadcastReceiver.EXTRA_NOTIFICATION_ID, notificationId.value)
        }

        return PendingIntent.getBroadcast(
            appContext,
            notificationId.value,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
    }
}
