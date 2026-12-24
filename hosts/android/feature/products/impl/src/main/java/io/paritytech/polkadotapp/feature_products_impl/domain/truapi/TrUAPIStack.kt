package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import android.content.Context
import io.paritytech.polkadotapp.chains.multiNetwork.KnownChains
import timber.log.Timber
import uniffi.truapi.BundledStack
import uniffi.truapi.ChainIdentifier
import uniffi.truapi.Stack
import uniffi.truapi.StackServices

/**
 * The Trinity stack this build runs, as the app bundles it.
 *
 * The build ships two assets: `stacks/stack.build.json`, the build config its build type selects through the
 * `truapi.stackBuildConfig.<buildType>` Gradle property, and `stacks/stack.json`, the descriptor copy the config
 * names. `:bindings:truapi-host` copies both from the core checkout's `stacks/`. The core reads the stack's link and
 * the build's policy on reserved values from the config, and checks the descriptor against the link's key if the link
 * carries one.
 */
object TrUAPIStack {
    fun bundled(context: Context): BundledStack {
        fun read(name: String) = context.assets.open("stacks/$name").use { it.readBytes() }
        return BundledStack(config = read("stack.build.json"), descriptor = read("stack.json"))
    }

    /** The ids this build keeps the stack's chains under. They hold for every copy of the stack. */
    fun knownChains(context: Context): KnownChains = with(bundled(context)) {
        KnownChains(
            people = chainId(ChainIdentifier.PEOPLE),
            assetHub = chainId(ChainIdentifier.ASSET_HUB),
            bulletIn = chainId(ChainIdentifier.BULLETIN),
        )
    }

    // Those of the copy the runtime starts from: the bundled one, or a newer one the core stored. Blocks while it opens
    // the core database.
    fun launchServices(context: Context): StackServices =
        bundled(context).launchServices(truapiDatabaseDirectory(context).apply { mkdirs() }.absolutePath)

    // Null when the bundled copy is missing or refused; the runtime reports the same failure when it starts.
    fun openedOrNull(context: Context): Stack? = runCatching { Stack.openBundled(bundled(context)) }
        .onFailure { Timber.e(it, "truapi: the bundled stack could not be opened") }
        .getOrNull()
}
