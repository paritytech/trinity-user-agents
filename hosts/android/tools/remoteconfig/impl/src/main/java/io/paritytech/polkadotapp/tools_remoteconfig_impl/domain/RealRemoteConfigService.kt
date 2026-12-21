package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import com.google.gson.Gson
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.awaitTrue
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.logSuccess
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.tools_remoteconfig_api.CoreFeatureFlags
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.truapi.CoreFlag
import uniffi.truapi.RemoteFlag
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class RealRemoteConfigService @Inject constructor(
    private val dataSource: RemoteConfigDataSource,
    private val coroutineDispatchers: CoroutineDispatchers,
    private val gson: Gson,
    private val coreFeatureFlags: CoreFeatureFlags,
) : RemoteConfigService, AppInitializer {
    private val isSynced = MutableStateFlow(false)
    private val syncingMutex = Mutex()
    private val flagForwardingMutex = Mutex()

    override fun init() {
        runCatching {
            dataSource.init()
        }
    }

    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> = runCatching {
        scope.launch(coroutineDispatchers.io) {
            forwardFlagsToCore()
            // The realtime listener fetches on its own, which must not happen before the sync has set the
            // environment signal the fetched values are picked by.
            awaitSynced()
            dataSource.configUpdates().collect { forwardFlagsToCore() }
        }
    }

    override suspend fun sync(): Result<Unit> = withContext(coroutineDispatchers.io) {
        syncingMutex.withLock {
            // Activated values stay valid once fetched; re-syncing would only reopen the window in which every
            // getSynced* caller is blocked, and a cancelled or failed re-sync would keep them blocked for good.
            if (isSynced.value) return@withLock Result.success(Unit)

            dataSource.sync()
                .onSuccess {
                    forwardFlagsToCore()
                    isSynced.value = true
                }
                .logSuccess("Remote config synced")
                .logFailure("Failed to sync remote config")
        }
    }

    override suspend fun getString(key: String): Result<String> {
        return runCatching { dataSource.getString(key) }
    }

    override suspend fun getSyncedString(key: String): Result<String> {
        return getSyncedValue { dataSource.getString(key) }
    }

    override suspend fun getSyncedFlag(flag: CoreFlag): Result<Boolean> = withContext(coroutineDispatchers.io) {
        getSyncedValue { coreFeatureFlags.isEnabled(flag) }
    }

    override suspend fun getLong(key: String): Result<Long> {
        return runCatching { dataSource.getLong(key) }
    }

    override suspend fun getSyncedLong(key: String): Result<Long> {
        return getSyncedValue { dataSource.getLong(key) }
    }

    override fun observeString(key: String): Flow<String> = flow {
        awaitSynced()
        emit(dataSource.getString(key))

        val updatesFlow = dataSource.configUpdates()
            .filter { updatedKeys -> key in updatedKeys }
            .map { dataSource.getString(key) }
        emitAll(updatesFlow)
    }.distinctUntilChanged()

    override suspend fun <T> getSyncedJsonObject(key: String, clazz: Class<T>): Result<T> {
        return getSyncedValue {
            val raw = dataSource.getString(key)
            gson.fromJson<T>(raw, clazz)
        }
    }

    override suspend fun <T> getJsonObject(key: String, clazz: Class<T>): Result<T> {
        return runCancellableCatching { gson.fromJson<T>(dataSource.getString(key), clazz) }
    }

    // The core replaces every Firebase value it holds, so the lock keeps a forward that read older values from
    // landing after one that read newer ones.
    private suspend fun forwardFlagsToCore() {
        flagForwardingMutex.withLock {
            runCancellableCatching {
                val onOffValues = dataSource.keys().mapNotNull { key ->
                    dataSource.getString(key).toBooleanStrictOrNull()?.let { enabled -> RemoteFlag(key, enabled) }
                }

                coreFeatureFlags.setRemoteValues(onOffValues)
            }.logFailure("Failed to forward Remote Config flags to the core")
        }
    }

    private suspend inline fun <R> getSyncedValue(retrieve: () -> R): Result<R> {
        return runCatching {
            awaitSynced()
            retrieve()
        }
    }

    private suspend fun awaitSynced() {
        isSynced.awaitTrue()
    }
}
