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
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.DeviceSyncException
import uniffi.truapi.NativeRuntimeConfigException

/**
 * The core database on a real device: the bundled SQLite in the shipped `.so`
 * opens a file in the app's no-backup directory, and a misconfigured directory
 * stops the runtime from starting.
 */
@RunWith(AndroidJUnit4::class)
class CoreDatabaseTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val remoteConfig = CoreRemoteConfigStore.open(storage = null)
    private val directory = context.noBackupFilesDir.resolve("truapi-test-${UUID.randomUUID()}")

    @After
    fun cleanUp() {
        directory.deleteRecursively()
    }

    @Test
    fun theCoreDatabaseOpensInTheConfiguredDirectory() {
        directory.mkdirs()
        val status = open().use { runBlocking { it.coreDatabaseStatus() } }

        val file = File(directory, "core.sqlite3")
        assertEquals(file.canonicalPath to 26u, status.path to status.schemaVersion)
        assertTrue("SQLite ${status.sqliteVersion} is not 3.x", status.sqliteVersion.startsWith("3."))
        assertTrue("database file was not created", file.exists())
    }

    @Test
    fun syncProgressCannotBeReadOrWrittenWithoutAnActivePairing() {
        directory.mkdirs()
        open().use { runtime ->
            val notPaired = DeviceSyncException.NotPaired::class.java
            assertThrows(notPaired) { runBlocking { runtime.deviceSyncCheckpoint(1L) } }
            assertThrows(notPaired) { runBlocking { runtime.advanceDeviceSyncCheckpoint(1L, 123uL) } }
            assertThrows(notPaired) { runBlocking { runtime.saveDeviceSyncOffer(1L, "offer") } }
        }
    }

    @Test
    fun aFailedOpenCanRetryWithTheSameRemoteConfigStore() {
        assertThrows(NativeRuntimeConfigException.DatabaseUnavailable::class.java) { open() }

        directory.mkdirs()
        val status = open().use { runBlocking { it.coreDatabaseStatus() } }
        assertEquals(File(directory, "core.sqlite3").canonicalPath, status.path)
    }

    private fun open() = TrUAPIHostRuntime(
        InertHostBridge(context),
        instrumentedRuntimeConfig(directory.absolutePath),
        remoteConfig,
        NoWorkers,
    )
}
