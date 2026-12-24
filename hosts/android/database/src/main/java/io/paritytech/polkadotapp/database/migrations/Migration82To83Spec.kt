package io.paritytech.polkadotapp.database.migrations

import androidx.room.DeleteTable
import androidx.room.migration.AutoMigrationSpec

@DeleteTable.Entries(
    DeleteTable(tableName = "tokenBalances"),
    DeleteTable(tableName = "tokenPrices"),
)
class Migration82To83Spec : AutoMigrationSpec
