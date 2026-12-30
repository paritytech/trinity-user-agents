package io.paritytech.polkadotapp.database.migrations

import androidx.room.migration.Migration
import androidx.sqlite.db.SupportSQLiteDatabase

class Migration83To84 : Migration(83, 84) {
    override fun migrate(db: SupportSQLiteDatabase) {
        // A paired host held an untagged remote slot. Other consumers may share its account.
        db.execSQL(
            "DELETE FROM `statement_store_slot_allocations` " +
                "WHERE `tag` IS NULL AND `signerDerivationPath` IS NULL " +
                "AND `accountId` IN (SELECT `statementStorePublicKey` FROM `sso_sessions`)"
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
