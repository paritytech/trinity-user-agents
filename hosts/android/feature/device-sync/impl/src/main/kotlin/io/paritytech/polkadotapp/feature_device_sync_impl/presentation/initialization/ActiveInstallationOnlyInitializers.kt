package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.initialization

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.common.presentation.AppInitializerPipeline
import io.paritytech.polkadotapp.feature_device_sync_api.di.ActiveInstallationOnly
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationStateProvider
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.runWhileThisInstallation
import kotlinx.coroutines.launch
import javax.inject.Inject

internal class ActiveInstallationOnlyInitializers @Inject constructor(
    @ActiveInstallationOnly initializers: Set<@JvmSuppressWildcards AppInitializer>,
    private val activeInstallationStateProvider: ActiveInstallationStateProvider,
) : AppInitializer {
    private val pipeline = AppInitializerPipeline(initializers)

    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> = runCatching {
        scope.launch {
            activeInstallationStateProvider.runWhileThisInstallation {
                with(ComputationalScope(this)) { pipeline.initialize() }
            }
        }
    }
}
