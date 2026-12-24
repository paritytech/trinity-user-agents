package io.paritytech.polkadotapp.database.migrations

import androidx.room.DeleteTable
import androidx.room.migration.AutoMigrationSpec

@DeleteTable(tableName = "tracked_extrinsics")
class Migration79To80Spec : AutoMigrationSpec
