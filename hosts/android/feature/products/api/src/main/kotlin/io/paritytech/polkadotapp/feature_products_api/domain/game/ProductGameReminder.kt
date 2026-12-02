package io.paritytech.polkadotapp.feature_products_api.domain.game

import uniffi.truapi.HostRemindNextGameResponse
import uniffi.truapi.ProductId

/** Reminds the player of a product's next game start; each product holds one reminder. */
interface ProductGameReminder {
    /**
     * Remind about the game of [productId] starting at [startsAtMillis] (Unix ms), replacing the reminder it holds, and
     * add it to the calendar. Asks the OS for notifications, exact alarms and the calendar, and when any is not granted
     * fails and drops the reminder [productId] held.
     */
    suspend fun schedule(productId: ProductId, startsAtMillis: Long): Result<HostRemindNextGameResponse>

    /** Return the held start time for [productId], if it has a reminder. */
    fun scheduledStartFor(productId: ProductId): Long?

    /** Drop [productId]'s reminder, if any. */
    suspend fun cancel(productId: ProductId)

    /** Drop the reminder at the product's request and report that cancellation. */
    suspend fun cancelByProduct(productId: ProductId)

    /** Re-arm the held reminders after a reboot, dropping those whose start has passed. */
    suspend fun restore()
}
