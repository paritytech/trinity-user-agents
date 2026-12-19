package io.paritytech.polkadotapp.tools_remoteconfig_api

import kotlinx.coroutines.flow.Flow

/**
 * The on/off flags the core declares, each under its Remote Config key.
 *
 * A flag is on when an override set in the debug menu says so, else when Firebase says so, else off. When the core's
 * database could not be opened there are no flags: every key reads off and the list is empty.
 */
interface CoreFeatureFlags {
    /**
     * Whether the flag under [key] is on. A key the core does not declare reads off.
     *
     * Safe to call from any thread.
     */
    fun isEnabled(key: String): Boolean

    /**
     * Every flag the core declares, in the order it declares them. Emits again after each change to a Firebase
     * value or to an override.
     */
    fun observeFlags(): Flow<List<FeatureFlag>>

    /**
     * Replaces every Firebase value the core holds with [values], the on/off values Remote Config holds by key.
     *
     * A flag whose key is missing has no Firebase value afterwards. A key the core does not declare is ignored.
     */
    fun setRemoteValues(values: Map<String, Boolean>)

    /**
     * Makes the flag under [key] read [enabled] from now on and after a restart, whatever Firebase holds. Setting
     * a flag back to the value it has without an override removes the override.
     *
     * Fails in a build without the debug menu, and when the override cannot be stored. The flag then reads as it
     * did before.
     */
    suspend fun setOverride(key: String, enabled: Boolean): Result<Unit>
}
