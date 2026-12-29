package io.paritytech.polkadotapp.database.migrations

import androidx.room.migration.Migration
import androidx.sqlite.db.SupportSQLiteDatabase

class Migration83To84 : Migration(83, 84) {
    override fun migrate(db: SupportSQLiteDatabase) {
        // The core keeps the paired hosts and starts with none, so the hosts paired here go, and with them the
        // statement slots that nothing would release for them.
        db.execSQL(
            "DELETE FROM `statement_store_slot_allocations` " +
                "WHERE `accountId` IN (SELECT `statementStorePublicKey` FROM `sso_sessions`)"
        )
        db.execSQL("DROP TABLE `sso_session_metadata`")
        db.execSQL("DROP TABLE `sso_sessions`")
        db.execSQL("DROP TABLE `sso_handled_requests`")
        db.execSQL(
            "CREATE TABLE IF NOT EXISTS `device_sync_checkpoints` " +
                "(`deviceStatementAccountId` BLOB NOT NULL, `outgoingUpdateTime` INTEGER, `lastSyncOfferId` TEXT, " +
                "PRIMARY KEY(`deviceStatementAccountId`))"
        )
    }
}
