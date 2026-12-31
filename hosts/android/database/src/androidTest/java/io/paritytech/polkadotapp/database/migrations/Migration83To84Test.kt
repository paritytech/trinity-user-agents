package io.paritytech.polkadotapp.database.migrations

import androidx.room.testing.MigrationTestHelper
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.paritytech.polkadotapp.database.AppDatabase
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class Migration83To84Test {
    @get:Rule
    val helper = MigrationTestHelper(
        InstrumentationRegistry.getInstrumentation(),
        AppDatabase::class.java
    )

    // A slot row is renewed every period for as long as it exists, and nothing else knows the hosts paired before
    // the core kept them. Their rows must go with them, and the slots of everything else must stay.
    @Test
    fun theSlotsOfTheHostsPairedBeforeAreGivenBackAndNoOthers() {
        helper.createDatabase(TEST_DB, 83).use {
            it.execSQL(
                "INSERT INTO sso_sessions (sharedSecretPublicKey, statementStorePublicKey) VALUES (X'0A', X'01')"
            )
            it.execSQL(
                """
                INSERT INTO statement_store_slot_allocations
                    (chainId, collection, accountId, seq, latestRenewedPeriod, sinceMillis, priorityLevel, tag, signerDerivationPath)
                VALUES ('people', 'devices', X'01', 1, 7, 0, 1, NULL, NULL),
                       ('people', 'devices', X'02', 2, 7, 0, 1, NULL, NULL),
                       ('people', 'devices', X'01', 3, 7, 0, 1, 'chat-signer', NULL),
                       ('people', 'devices', X'01', 4, 7, 0, 1, NULL, '//chat')
                """.trimIndent()
            )
        }

        helper.runMigrationsAndValidate(TEST_DB, 84, true, Migration83To84()).use { migrated ->
            migrated.query("SELECT seq FROM statement_store_slot_allocations ORDER BY seq").use { slots ->
                val kept = buildList { while (slots.moveToNext()) add(slots.getInt(0)) }

                assertEquals(listOf(2, 3, 4), kept)
            }
            migrated.query("SELECT 1 FROM sqlite_master WHERE name = 'device_sync_checkpoints'").use {
                assertFalse("Sync progress belongs to the pairing in the core", it.moveToFirst())
            }
        }
    }

    private companion object {
        const val TEST_DB = "paired-hosts-migration-test"
    }
}
