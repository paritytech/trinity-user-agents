package io.paritytech.polkadotapp.feature_dotns_impl.presentation

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import kotlinx.coroutines.launch
import timber.log.Timber
import javax.inject.Inject

/**
 * Removes the TLD that older builds read from the People chain and saved.
 *
 * Accounts and keys derive under the TLD, so a saved TLD that differs from the stack's means this install's accounts
 * moved to other keys. The app cannot show that otherwise, so it is logged under a tag that leaves the device on builds
 * that report to Sentry. Runs on every launch: a second run finds nothing to remove.
 */
internal class SavedDotNsTldCleanup @Inject constructor(
    private val preferences: Preferences,
    private val tldProvider: DotNsTldProvider,
    private val coroutineDispatchers: CoroutineDispatchers,
) : AppInitializer {
    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> = runCatching {
        // The app runs its initializers on the main thread, where reading the stack's TLD would load the core and
        // reading the saved one waits for the preferences file to load.
        scope.launch(coroutineDispatchers.io) {
            val savedTld = preferences.getString(KEY) ?: return@launch
            val stackTld = tldProvider.currentTldOrNull()?.value ?: return@launch
            if (savedTld != stackTld) {
                Timber.tag("truapi.stack").w("The saved dotNS TLD %s differs from the stack's TLD %s", savedTld, stackTld)
            }
            preferences.removeField(KEY)
        }
    }

    companion object {
        /** Where older builds saved the TLD. */
        const val KEY = "dotns_tld"
    }
}
