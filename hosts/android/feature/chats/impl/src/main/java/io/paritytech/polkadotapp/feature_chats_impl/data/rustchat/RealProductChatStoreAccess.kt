package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_chats_api.domain.ProductChatStoreAccess
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import timber.log.Timber
import uniffi.truapi.LegacyRoomOwnership
import uniffi.truapi.NativeChatStore
import uniffi.truapi.ProductId
import uniffi.truapi.openChatStore
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject
import javax.inject.Singleton

/**
 * Opens the one Rust chat store handle for the process, in the backup-excluded app storage, and
 * runs the legacy native product-room import once before the handle is handed out. The runtime,
 * the app's readers and the footer observer share this handle. If the file cannot open, or the
 * legacy rooms cannot even be enumerated, the store stays unavailable and product rooms fail
 * closed instead of writing to the native product-room tables.
 */
@Singleton
class RealProductChatStoreAccess @Inject constructor(
    @param:ApplicationContext private val context: Context,
    private val legacyImporter: LegacyProductRoomImporter,
    private val dispatchers: CoroutineDispatchers,
) : ProductChatStoreAccess {
    private val initMutex = Mutex()

    @Volatile
    private var initialized = false

    @Volatile
    private var store: NativeChatStore? = null

    private val legacyOwnership = ConcurrentHashMap<LegacyRoomKey, LegacyRoomOwnership>()

    override fun chatDatabaseFile(): File {
        val directory = context.noBackupFilesDir.resolve(DATABASE_DIRECTORY).apply { mkdirs() }
        return directory.resolve(DATABASE_FILE)
    }

    override suspend fun awaitStore(): NativeChatStore? {
        if (initialized) return store
        return initMutex.withLock {
            if (!initialized) {
                withContext(NonCancellable + dispatchers.io) { initialize() }
            }
            store
        }
    }

    override fun legacyRoomOwnership(productId: ProductId, roomId: String): LegacyRoomOwnership? =
        legacyOwnership[LegacyRoomKey(productId.value, roomId)]

    private suspend fun initialize() {
        val opened = try {
            openChatStore(chatDatabaseFile().absolutePath)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            Timber.e(error, "Rust chat store could not open")
            initialized = true
            return
        }
        val report = try {
            legacyImporter.importAll(opened)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            Timber.e(error, "Legacy product rooms could not be read")
            null
        }
        if (report == null) {
            runCatching { opened.closeDatabase() }
                .onFailure { Timber.w(it, "Rust chat store did not close after a failed import") }
        } else {
            legacyOwnership.putAll(report.ownership)
            store = opened
        }
        initialized = true
    }

    companion object {
        const val DATABASE_DIRECTORY = "truapi"
        const val DATABASE_FILE = "chat.sqlite3"
    }
}
