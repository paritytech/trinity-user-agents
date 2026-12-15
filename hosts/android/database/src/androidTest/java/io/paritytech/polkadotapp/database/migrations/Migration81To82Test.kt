package io.paritytech.polkadotapp.database.migrations

import androidx.room.testing.MigrationTestHelper
import androidx.sqlite.db.SupportSQLiteDatabase
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.paritytech.polkadotapp.database.AppDatabase
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class Migration81To82Test {
    @get:Rule
    val helper = MigrationTestHelper(
        InstrumentationRegistry.getInstrumentation(),
        AppDatabase::class.java
    )

    // The migration only adds the declarations table, so a product room, its messages, the contact and device state
    // of a direct chat, and the request content and voucher state that version 81 added keep their rows. A room starts
    // with no declarations, and a new row starts at configuration generation 0.
    @Test
    fun keepsExistingRowsAndStartsWithoutDeclarations() {
        helper.createDatabase(TEST_DB, 81).apply {
            execSQL("INSERT INTO chat_rooms (id, createdAt, name, icon) VALUES (X'01', 3, 'Lobby', NULL)")
            execSQL(
                "INSERT INTO chat_messages (id, chatId, timestamp, updatedAt, sortOrder, status, type, searchableContent, " +
                    "content, replyToMessageId, isInternal, origintype, originkey) " +
                    "VALUES ('m1', X'01', 1, 1, 1, 'NEW', 'TEXT', 'hi', X'00', NULL, 0, 'MIDDLEWARE', X'02')"
            )
            execSQL(
                "INSERT INTO contacts (accountId, chatKey, ourMetaAccountId, sharedSecretDerivationPath) " +
                    "VALUES (X'0A', X'0B', 1, '//contact')"
            )
            execSQL(
                "INSERT INTO contact_devices (contactAccountId, statementAccountId, encryptionPublicKey, status, " +
                    "statusSentAt, locallyUpdatedAt) VALUES (X'0A', X'0C', X'0D', 'INACTIVE', 5, 7)"
            )
            execSQL(
                "INSERT INTO chat_requests (id, timestamp, direction, status, encodedContent) " +
                    "VALUES ('r1', 9, 'INCOMING', 'PENDING', X'0E0F')"
            )
            execSQL(
                "INSERT INTO recycler_vouchers (installationId, ringVrfKeyIndex, ringVrfPublicKey, recyclerValue, " +
                    "aliasUnloaded) VALUES (X'10', 2, X'11', 100, 1)"
            )
            close()
        }

        val migrated = helper.runMigrationsAndValidate(TEST_DB, 82, true)
        try {
            assertEquals(listOf(listOf("3", "Lobby")), migrated.rows("SELECT createdAt, name FROM chat_rooms"))
            assertEquals(listOf(listOf("m1", "hi")), migrated.rows("SELECT id, searchableContent FROM chat_messages"))
            assertEquals(
                listOf(listOf("INACTIVE", "5", "7")),
                migrated.rows("SELECT status, statusSentAt, locallyUpdatedAt FROM contact_devices"),
            )
            assertEquals(listOf(listOf("r1", "0E0F")), migrated.rows("SELECT id, hex(encodedContent) FROM chat_requests"))
            assertEquals(listOf(listOf("2", "1")), migrated.rows("SELECT ringVrfKeyIndex, aliasUnloaded FROM recycler_vouchers"))
            assertEquals(emptyList<List<String?>>(), migrated.rows("SELECT chatId FROM chat_room_declarations"))

            migrated.execSQL("INSERT INTO chat_room_declarations (chatId, description, placeholder) VALUES (X'01', 'A room', 'No games yet')")
            assertEquals(
                listOf(listOf("0", "A room", "No games yet")),
                migrated.rows("SELECT configGeneration, description, placeholder FROM chat_room_declarations"),
            )
        } finally {
            migrated.close()
        }
    }

    private fun SupportSQLiteDatabase.rows(sql: String): List<List<String?>> = query(sql).use { cursor ->
        buildList {
            while (cursor.moveToNext()) add((0 until cursor.columnCount).map(cursor::getString))
        }
    }

    private companion object {
        const val TEST_DB = "chat-room-declarations-migration-test"
    }
}
