package io.parity.truapi

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.util.UUID
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.truapi.CoreFlagStore
import uniffi.truapi.FlagOverrides
import uniffi.truapi.NativeCoreDatabaseException

/**
 * The core database on a real device: the bundled SQLite in the shipped `.so`
 * opens a file in the app's no-backup directory, and a misconfigured directory
 * stops the flag store a runtime starts on from opening.
 */
@RunWith(AndroidJUnit4::class)
class CoreDatabaseTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val directory = context.noBackupFilesDir.resolve("truapi-test-${UUID.randomUUID()}")

    @After
    fun cleanUp() {
        directory.deleteRecursively()
    }

    @Test
    fun theCoreDatabaseOpensInTheConfiguredDirectory() {
        directory.mkdirs()
        val flags = CoreFlagStore.open(directory.absolutePath, FlagOverrides.IGNORED)
        val runtime = TrUAPIHostRuntime(InertHostBridge(context), instrumentedRuntimeConfig(), flags, NoWorkers)

        val status = runtime.use { runBlocking { it.coreDatabaseStatus() } }

        val file = File(directory, "core.sqlite3")
        assertEquals(file.canonicalPath to 24u, status.path to status.schemaVersion)
        assertTrue("SQLite ${status.sqliteVersion} is not 3.x", status.sqliteVersion.startsWith("3."))
        assertTrue("database file was not created", file.exists())
    }

    @Test
    fun aMissingDirectoryStopsTheFlagStoreFromOpening() {
        assertThrows(NativeCoreDatabaseException.Unavailable::class.java) {
            CoreFlagStore.open(directory.absolutePath, FlagOverrides.IGNORED)
        }
    }
}
