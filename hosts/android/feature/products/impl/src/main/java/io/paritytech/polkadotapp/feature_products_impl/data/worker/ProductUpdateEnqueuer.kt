package io.paritytech.polkadotapp.feature_products_impl.data.worker

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import dagger.hilt.android.qualifiers.ApplicationContext
import java.util.concurrent.TimeUnit
import javax.inject.Inject
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.seconds

class ProductUpdateEnqueuer @Inject constructor(
    @param:ApplicationContext private val context: Context,
) {
    fun enqueue() {
        val request = PeriodicWorkRequestBuilder<ProductUpdateWorker>(INTERVAL.inWholeSeconds, TimeUnit.SECONDS)
            .setConstraints(
                Constraints.Builder()
                    .setRequiredNetworkType(NetworkType.UNMETERED)
                    .setRequiresBatteryNotLow(true)
                    .build()
            )
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, FIRST_RETRY_DELAY.inWholeSeconds, TimeUnit.SECONDS)
            .build()

        WorkManager.getInstance(context)
            .enqueueUniquePeriodicWork(ProductUpdateWorker.WORK_NAME, ExistingPeriodicWorkPolicy.KEEP, request)
    }

    private companion object {
        val INTERVAL = 4.hours
        val FIRST_RETRY_DELAY = 30.seconds
    }
}
