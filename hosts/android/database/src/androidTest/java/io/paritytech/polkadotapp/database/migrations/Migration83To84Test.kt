package io.paritytech.polkadotapp.database.migrations

import androidx.room.testing.MigrationTestHelper
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.paritytech.polkadotapp.database.AppDatabase
import org.junit.Assert.assertEquals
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
        helper.createDatabase(TEST_DB, 83).apply {
            execSQL(
                "INSERT INTO sso_sessions (sharedSecretPublicKey, statementStorePublicKey) VALUES (X'0A', X'01')"
            )
            execSQL(slotOf("X'01'", seq = 1))
            execSQL(slotOf("X'02'", seq = 2))
            close()
        }

        val migrated = helper.runMigrationsAndValidate(TEST_DB, 84, true, Migration83To84())
        try {
            migrated.query("SELECT seq FROM statement_store_slot_allocations").use { slots ->
                val kept = buildList { while (slots.moveToNext()) add(slots.getInt(0)) }

                assertEquals(listOf(2), kept)
            }
        } finally {
            migrated.close()
        }
    }

    private fun slotOf(accountId: String, seq: Int) =
        "INSERT INTO statement_store_slot_allocations " +
            "(chainId, collection, accountId, seq, latestRenewedPeriod, sinceMillis, priorityLevel) " +
            "VALUES ('people', 'devices', $accountId, $seq, 7, 0, 1)"

    private companion object {
        const val TEST_DB = "paired-hosts-migration-test"
    }
}
