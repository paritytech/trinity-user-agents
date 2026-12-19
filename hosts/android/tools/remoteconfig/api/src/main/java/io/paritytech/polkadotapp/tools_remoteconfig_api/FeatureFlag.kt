package io.paritytech.polkadotapp.tools_remoteconfig_api

/**
 * A flag the core declares, with the values that decide it.
 *
 * @property remoteValue the value Firebase holds, `null` when Firebase lacks the key
 * @property override the value set in the debug menu, `null` without one
 * @property value what a read answers: the override, else the Firebase value, else off
 */
data class FeatureFlag(val key: String, val remoteValue: Boolean?, val override: Boolean?, val value: Boolean)
