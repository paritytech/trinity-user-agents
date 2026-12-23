package io.paritytech.polkadotapp.database

import androidx.room.withTransaction
import io.paritytech.polkadotapp.common.data.storage.DatabaseWriteLock

class RoomDatabaseWriteLock(
    private val database: AppDatabase,
) : DatabaseWriteLock {
    override suspend fun <T> withWriteLock(block: suspend () -> T): T = database.withTransaction(block)
}
