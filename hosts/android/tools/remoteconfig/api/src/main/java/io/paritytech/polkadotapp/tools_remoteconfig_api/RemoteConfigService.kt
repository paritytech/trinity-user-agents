package io.paritytech.polkadotapp.tools_remoteconfig_api

import kotlinx.coroutines.flow.Flow

interface RemoteConfigService {
    /**
     * This method has to be called once
     */
    fun init()

    suspend fun sync(): Result<Unit>

    suspend fun getSyncedString(key: String): Result<String>

    suspend fun getString(key: String): Result<String>

    /**
     * Whether the core flag under [key] is on, as [CoreFeatureFlags.isEnabled] answers it once the sync has
     * forwarded the fetched values.
     */
    suspend fun getSyncedBoolean(key: String): Result<Boolean>

    suspend fun getSyncedLong(key: String): Result<Long>

    suspend fun getLong(key: String): Result<Long>

    fun observeString(key: String): Flow<String>

    /**
     * Parses [T] from JSON value. [T] should not be a generic type
     */
    suspend fun <T> getSyncedJsonObject(key: String, clazz: Class<T>): Result<T>

    /**
     * Parses [T] from the last activated JSON value without waiting for a sync, so it can be stale or absent.
     * [T] should not be a generic type
     */
    suspend fun <T> getJsonObject(key: String, clazz: Class<T>): Result<T>
}

suspend inline fun <reified T> RemoteConfigService.getSyncedJsonObject(key: String): Result<T> {
    return getSyncedJsonObject(key, T::class.java)
}

suspend inline fun <reified T> RemoteConfigService.getJsonObject(key: String): Result<T> {
    return getJsonObject(key, T::class.java)
}
