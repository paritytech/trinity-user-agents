package io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map

enum class ActiveInstallationState {
    THIS_INSTALLATION,
    HANDING_OVER_TO_ANOTHER_INSTALLATION,
    UNKNOWN,
    NOT_THIS_INSTALLATION,
}

interface ActiveInstallationStateProvider {
    fun observeState(): Flow<ActiveInstallationState>
}

suspend fun ActiveInstallationStateProvider.runWhileThisInstallation(block: suspend CoroutineScope.() -> Unit) {
    observeState()
        .map { it == ActiveInstallationState.THIS_INSTALLATION }
        .distinctUntilChanged()
        .collectLatest { isThisInstallation ->
            if (isThisInstallation) coroutineScope { block() }
        }
}
