package io.parity.truapi

import android.database.sqlite.SQLiteDatabase
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.truapi.ExecutableKind
import uniffi.truapi.HostDevicePermissionRequest
import uniffi.truapi.HostFeatureSupportedRequest
import uniffi.truapi.HostRejection
import uniffi.truapi.PermissionAuthorizationEntry
import uniffi.truapi.PermissionAuthorizationRequest
import uniffi.truapi.PermissionAuthorizationStatus
import uniffi.truapi.PermissionDecision
import uniffi.truapi.ProductExecutionConfig
import uniffi.truapi.ProductId
import uniffi.truapi.RemotePermission
import java.io.File
import java.security.KeyStore
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.io.path.createTempDirectory

@RunWith(AndroidJUnit4::class)
class PermissionAdministrationTest {
    @Test
    fun persistedGrantsSettingsRevocationAndFailureShareProcessAuthority() = runBlocking {
        val bridge = Bridge()
        val config = instrumentedRuntimeConfig(createTempDirectory("truapi-permissions").toString())
        val productId = ProductId.parse("game.testnet").getOrThrow()
        val otherId = ProductId.parse("other.testnet").getOrThrow()
        val request = PermissionAuthorizationRequest.Device(HostDevicePermissionRequest.CAMERA)
        TrUAPIHostRuntime(bridge, config).use { runtime ->
            runtime.setPermissionAuthorizationStatus(productId, request, PermissionAuthorizationStatus.AUTHORIZED)
        }
        // A fresh process runtime must enumerate existing backend keys, not just its new prompt history.
        TrUAPIHostRuntime(bridge, config).use { runtime ->
            assertEquals(listOf(PermissionAuthorizationEntry(request, PermissionAuthorizationStatus.AUTHORIZED)),
                runtime.permissionAuthorizations(productId))
            runtime.openProductExecution(bridge, ProductExecutionConfig(productId, ExecutableKind.APP)).use { execution ->
                runtime.openProductExecution(bridge, ProductExecutionConfig(otherId, ExecutableKind.APP)).use { other ->
                    val revision = runtime.permissionAuthorizationRevision(productId)
                    runtime.setPermissionAuthorizationStatus(productId, request, PermissionAuthorizationStatus.DENIED)
                    assertTrue(execution.isClosed())
                    assertFalse(other.isClosed())
                    assertTrue(bridge.changed.contains(productId))
                    assertFalse(runtime.setPermissionAuthorizationStatusIfCurrent(
                        productId, request, PermissionAuthorizationStatus.AUTHORIZED, revision,
                    ))
                    assertEquals(listOf(PermissionAuthorizationEntry(request, PermissionAuthorizationStatus.DENIED)),
                        runtime.importPermissionAuthorizations(productId, listOf(
                            PermissionAuthorizationEntry(request, PermissionAuthorizationStatus.AUTHORIZED),
                        )))
                }
            }
            runtime.setPermissionAuthorizationStatus(productId, request, PermissionAuthorizationStatus.NOT_DETERMINED)
            runtime.openProductExecution(bridge, ProductExecutionConfig(productId, ExecutableKind.APP)).use { reopened ->
                assertFalse(reopened.isClosed())
                assertEquals(PermissionAuthorizationStatus.NOT_DETERMINED, runtime.permissionAuthorizations(productId).single().status)
                runtime.setPermissionAuthorizationStatus(productId, request, PermissionAuthorizationStatus.DENIED)
                assertTrue(reopened.isClosed())
            }
            bridge.store.failWrites = true
            assertTrue(runCatching {
                runtime.setPermissionAuthorizationStatus(productId, request, PermissionAuthorizationStatus.AUTHORIZED)
            }.isFailure)
            assertEquals(PermissionAuthorizationStatus.DENIED, runtime.permissionAuthorizations(productId).single().status)
        }
    }

    @Test
    fun nativeChatAndReleasedAppManifestCanPersistUnderTheSameLegacyBytes() = runBlocking {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        val namespace = "test-${UUID.randomUUID()}"
        // AppManifest("a" repeated 63) and a deployed wallet-owned Chat index can
        // have identical physical SCALE bytes except for the new canonical Chat tag.
        val manifest = byteArrayOf(16, 252.toByte()) + ByteArray(63) { 'a'.code.toByte() }
        val chat = manifest.copyOf().apply { this[0] = 25 }
        try {
            AndroidHostCoreStorage(context, namespace).use { storage ->
                storage.write(chat, byteArrayOf(7))
                storage.write(manifest, byteArrayOf(9))
            }
            AndroidHostCoreStorage(context, namespace).use { storage ->
                assertArrayEquals(byteArrayOf(7), storage.read(chat))
                assertArrayEquals(byteArrayOf(9), storage.read(manifest))
                val keys = storage.keys()
                assertEquals(2, keys.size)
                assertTrue(keys.any { it.contentEquals(chat) })
                assertTrue(keys.any { it.contentEquals(manifest) })
                storage.clear(chat)
                assertNull(storage.read(chat))
                assertArrayEquals(byteArrayOf(9), storage.read(manifest))
            }
        } finally {
            SQLiteDatabase.deleteDatabase(File(context.noBackupFilesDir, "truapi-core-$namespace.sqlite"))
            KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
                .deleteEntry("io.parity.truapi.core.$namespace")
        }
    }

    private class Bridge : HostBridge {
        val changed = CopyOnWriteArrayList<ProductId>()
        val store = Storage()
        override val storage: HostStorage = store
        override val coreStorage: HostCoreStorage = store
        override fun permissionAuthorizationsChanged(productId: ProductId) { changed.add(productId) }
        override suspend fun navigateTo(url: String) = Unit
        override suspend fun featureSupported(request: HostFeatureSupportedRequest) = false
        override suspend fun devicePermission(product: ProductExecutionConfig, request: HostDevicePermissionRequest) = PermissionDecision.DENY
        override suspend fun remotePermission(product: ProductExecutionConfig, request: RemotePermission) = PermissionDecision.DENY
    }

    private class Storage : HostCoreStorage, HostStorage {
        override val storageIdentifier = "permission-admin-${java.util.UUID.randomUUID()}"
        private val core = ConcurrentHashMap<List<Byte>, ByteArray>()
        private val product = ConcurrentHashMap<String, ByteArray>()
        @Volatile var failWrites = false
        override suspend fun keys(): List<ByteArray> = core.keys.map { it.toByteArray() }
        override suspend fun read(key: ByteArray): ByteArray? = core[key.toList()]
        override suspend fun write(key: ByteArray, value: ByteArray) {
            if (failWrites) throw HostRejection.Rejected("disk full")
            core[key.toList()] = value
        }
        override suspend fun clear(key: ByteArray) { core.remove(key.toList()) }
        override suspend fun read(key: String): ByteArray? = product[key]
        override suspend fun write(key: String, value: ByteArray) { product[key] = value }
        override suspend fun clear(key: String) { product.remove(key) }
    }
}
