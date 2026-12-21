package io.paritytech.polkadotapp.tools_remoteconfig_impl.domain

import com.google.gson.Gson
import dagger.Lazy
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.awaitTrue
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.logSuccess
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import io.paritytech.polkadotapp.tools_remoteconfig_impl.data.RemoteConfigDataSource
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.emitAll
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.truapi.CoreRemoteConfig
import uniffi.truapi.CoreRemoteConfigRawValue
import uniffi.truapi.CoreRemoteConfigState
import uniffi.truapi.CoreRemoteConfigStore
import uniffi.truapi.CoreRemoteConfigValue
import uniffi.truapi.NativeRemoteConfigObserver
import javax.inject.Inject
import javax.inject.Singleton

// Restoring debug overrides can touch the keystore, so first use stays on the IO dispatcher.
@Singleton
class RealRemoteConfigService @Inject constructor(
    private val dataSource: RemoteConfigDataSource,
    private val coroutineDispatchers: CoroutineDispatchers,
    private val gson: Gson,
    private val store: Lazy<CoreRemoteConfigStore>,
) : RemoteConfigService, AppInitializer {
    private val isSynced = MutableStateFlow(false)
    private val syncingMutex = Mutex()
    private val forwardingMutex = Mutex()
    private val hasForwarded = MutableStateFlow(false)

    private val storeChanges = callbackFlow<Unit> {
        val subscription = runCancellableCatching {
            store.get().observeChanges(object : NativeRemoteConfigObserver {
                override fun onChange() {
                    trySend(Unit)
                }
            })
        }.logFailure("Failed to observe Remote Config changes").getOrNull()

        // Subscribe first so a change during the initial read cannot be missed.
        trySend(Unit)
        if (subscription == null) {
            close()
        } else {
            awaitClose {
                subscription.cancel()
                subscription.close()
            }
        }
    }.conflate().flowOn(coroutineDispatchers.io)

    override fun init() {
        runCatching {
            dataSource.init()
        }
    }

    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> = runCatching {
        scope.launch(coroutineDispatchers.io) {
            forwardValuesToCore()
            // The realtime listener fetches on its own, which must not happen before the sync has set the
            // environment signal the fetched values are picked by.
            awaitSynced()
            dataSource.configUpdates().collect { forwardValuesToCore() }
        }
    }

    override suspend fun sync(): Result<Unit> = withContext(coroutineDispatchers.io) {
        syncingMutex.withLock {
            // Activated values stay valid once fetched; re-syncing would only reopen the window in which every
            // getSynced* caller is blocked, and a cancelled or failed re-sync would keep them blocked for good.
            if (isSynced.value) return@withLock Result.success(Unit)

            dataSource.sync()
                .onSuccess {
                    forwardValuesToCore()
                    isSynced.value = true
                }
                .logSuccess("Remote config synced")
                .logFailure("Failed to sync remote config")
        }
    }

    override suspend fun awaitActivatedValues() = withContext(coroutineDispatchers.io) {
        if (!hasForwarded.value) forwardValuesToCore()
    }

    override suspend fun getString(key: CoreRemoteConfig): Result<String> {
        return runCatching { value(key) }
    }

    override suspend fun getSyncedString(key: CoreRemoteConfig): Result<String> {
        return getSyncedValue { value(key) }
    }

    override suspend fun getSyncedBoolean(key: CoreRemoteConfig): Result<Boolean> {
        return getSyncedValue { value(key) }
    }

    override fun observeString(key: CoreRemoteConfig): Flow<String> = observeValue(key)

    override fun observeLong(key: CoreRemoteConfig): Flow<Long> = observeValue(key)

    override suspend fun <T> getSyncedJsonObject(key: CoreRemoteConfig, clazz: Class<T>): Result<T> {
        return getSyncedValue {
            val raw = value<String>(key)
            gson.fromJson<T>(raw, clazz)
        }
    }

    override suspend fun <T> getJsonObject(key: CoreRemoteConfig, clazz: Class<T>): Result<T> {
        return runCancellableCatching { gson.fromJson<T>(value<String>(key), clazz) }
    }

    fun observeStates(): Flow<List<CoreRemoteConfigState>> =
        storeChanges.onStart { awaitActivatedValues() }.map { store.get().states() }.flowOn(coroutineDispatchers.io)

    suspend fun setOverride(key: CoreRemoteConfig, value: CoreRemoteConfigValue): Result<Unit> =
        edit { setOverride(key, value) }

    suspend fun clearOverrides(): Result<Unit> = edit { clearOverrides() }

    private suspend fun edit(action: CoreRemoteConfigStore.() -> Unit): Result<Unit> =
        withContext(coroutineDispatchers.io) {
            runCancellableCatching {
                awaitActivatedValues()
                store.get().action()
            }
        }

    // The core replaces every Firebase value it holds, so the lock keeps a forward that read older values from
    // landing after one that read newer ones.
    private suspend fun forwardValuesToCore() {
        forwardingMutex.withLock {
            runCancellableCatching {
                val activatedKeys = dataSource.keys()
                val values = store.get().states()
                    .filter { state -> state.name in activatedKeys }
                    .map { state -> CoreRemoteConfigRawValue(state.name, dataSource.getString(state.name)) }

                store.get().setRemoteValues(values)
            }.logFailure("Failed to forward Remote Config values to the core")
            hasForwarded.value = true
        }
    }

    private inline fun <reified T> observeValue(key: CoreRemoteConfig): Flow<T> = flow {
        awaitSynced()
        emitAll(storeChanges.map { value<T>(key) })
    }.distinctUntilChanged()

    private suspend inline fun <reified T> value(key: CoreRemoteConfig): T = withContext(coroutineDispatchers.io) {
        awaitActivatedValues()
        store.get().value(key).kotlinValue as T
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

internal val CoreRemoteConfigValue.kotlinValue: Any
    get() = when (this) {
        is CoreRemoteConfigValue.Bool -> v1
        is CoreRemoteConfigValue.Number -> v1
        is CoreRemoteConfigValue.Text -> v1
    }
