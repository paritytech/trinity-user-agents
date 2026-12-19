package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.common.utils.isEnabled
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.tools_remoteconfig_api.CoreFeatureFlags
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.withContext
import uniffi.truapi.CoreFlag
import uniffi.truapi.CoreFlagState
import uniffi.truapi.CoreFlagStore
import uniffi.truapi.FlagOverrides
import uniffi.truapi.RemoteFlag
import java.io.File
import javax.inject.Inject
import javax.inject.Singleton

// Scoped on the class, not on its binding: TrUAPIHostRuntimeProvider injects this type and has to get the store
// that the CoreFeatureFlags binding reads and writes.
@Singleton
class RealCoreFeatureFlags @Inject constructor(
    @param:ApplicationContext private val context: Context,
    private val dispatchers: CoroutineDispatchers,
) : CoreFeatureFlags {
    // A failed open is kept, so the runtime fails to start for the reason the flags read off.
    val store: Result<CoreFlagStore> by lazy {
        runCatching {
            CoreFlagStore.open(
                truapiDatabaseDirectory(context).apply { mkdirs() }.absolutePath,
                if (FeatureOption.DEBUG_MENU.isEnabled) FlagOverrides.ACCEPTED else FlagOverrides.IGNORED,
            )
        }.logFailure("Failed to open the core's feature flags")
    }

    private val changes = MutableStateFlow(0)

    override fun isEnabled(flag: CoreFlag): Boolean = store.map { opened -> opened.flag(flag) }.getOrDefault(false)

    override fun observeFlags(): Flow<Result<List<CoreFlagState>>> =
        changes.map { store.map { opened -> opened.flags() } }.flowOn(dispatchers.io)

    override fun setRemoteValues(values: Map<String, Boolean>) {
        store.onSuccess { opened ->
            opened.setRemoteFlags(values.map { (key, enabled) -> RemoteFlag(key, enabled) })
            changes.update { count -> count + 1 }
        }
    }

    override suspend fun setOverride(flag: CoreFlag, enabled: Boolean): Result<Unit> = withContext(dispatchers.io) {
        store.mapCatching { opened ->
            opened.setFlagOverride(flag, enabled)
            changes.update { count -> count + 1 }
        }
    }
}

/**
 * Where the core keeps its database, and the funding resume marker with it: under `noBackupFilesDir`, as a
 * durable-transaction ledger restored onto another device would act on transactions that already settled.
 */
internal fun truapiDatabaseDirectory(context: Context): File = context.noBackupFilesDir.resolve("truapi")
