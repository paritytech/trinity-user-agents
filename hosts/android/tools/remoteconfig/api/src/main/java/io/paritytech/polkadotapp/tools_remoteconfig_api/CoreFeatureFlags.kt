package io.paritytech.polkadotapp.tools_remoteconfig_api

import kotlinx.coroutines.flow.Flow
import uniffi.truapi.CoreFlag
import uniffi.truapi.CoreFlagState
import uniffi.truapi.RemoteFlag

/**
 * The on/off flags the core declares.
 *
 * A flag is on when an override set in the debug menu says so, else when Firebase says so, else off. When the core's
 * database could not be opened, every flag reads off and the list fails with the reason.
 */
interface CoreFeatureFlags {
    /**
     * Whether [flag] is on.
     *
     * The first read in a process can open the core's database, so it belongs off the main thread.
     */
    fun isEnabled(flag: CoreFlag): Boolean

    /**
     * Every flag the core declares, in the order it declares them, or why the core's database could not be opened.
     * Emits again after each change to a Firebase value or to an override.
     */
    fun observeFlags(): Flow<Result<List<CoreFlagState>>>

    /**
     * Replaces every Firebase value the core holds with [values], the on/off values Remote Config holds by key.
     *
     * A flag whose key is missing has no Firebase value afterwards. A key the core does not declare is ignored.
     */
    fun setRemoteValues(values: List<RemoteFlag>)

    /**
     * Makes [flag] read [enabled] from now on and after a restart, whatever Firebase holds. Setting a flag back to
     * the value it has without an override removes the override.
     *
     * Fails in a build without the debug menu, and when the override cannot be stored. The flag then reads as it
     * did before.
     */
    suspend fun setOverride(flag: CoreFlag, enabled: Boolean): Result<Unit>
}
