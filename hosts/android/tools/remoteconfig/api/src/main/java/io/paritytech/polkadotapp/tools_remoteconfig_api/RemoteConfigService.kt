package io.paritytech.polkadotapp.tools_remoteconfig_api

import kotlinx.coroutines.flow.Flow
import uniffi.truapi.CoreRemoteConfig

/**
 * Reads the Remote Config values the core declares.
 *
 * A read answers the debug menu's override when one is set, else the value Firebase holds, else off, 0 or an empty
 * string. Reading a key as another type than the one the core declares for it fails.
 */
interface RemoteConfigService {
    /**
     * This method has to be called once
     */
    fun init()

    suspend fun sync(): Result<Unit>

    /**
     * Suspends until reads answer the values an earlier launch left on the device, which is as much as a read that
     * does not wait for [sync] promises.
     */
    suspend fun awaitActivatedValues()

    suspend fun getSyncedString(key: CoreRemoteConfig): Result<String>

    suspend fun getString(key: CoreRemoteConfig): Result<String>

    suspend fun getSyncedBoolean(key: CoreRemoteConfig): Result<Boolean>

    fun observeString(key: CoreRemoteConfig): Flow<String>

    fun observeLong(key: CoreRemoteConfig): Flow<Long>

    /**
     * Parses [T] from JSON value. [T] should not be a generic type
     */
    suspend fun <T> getSyncedJsonObject(key: CoreRemoteConfig, clazz: Class<T>): Result<T>

    /**
     * Parses [T] from the last activated JSON value without waiting for a sync, so it can be stale or absent.
     * [T] should not be a generic type
     */
    suspend fun <T> getJsonObject(key: CoreRemoteConfig, clazz: Class<T>): Result<T>
}

suspend inline fun <reified T> RemoteConfigService.getSyncedJsonObject(key: CoreRemoteConfig): Result<T> {
    return getSyncedJsonObject(key, T::class.java)
}

suspend inline fun <reified T> RemoteConfigService.getJsonObject(key: CoreRemoteConfig): Result<T> {
    return getJsonObject(key, T::class.java)
}
