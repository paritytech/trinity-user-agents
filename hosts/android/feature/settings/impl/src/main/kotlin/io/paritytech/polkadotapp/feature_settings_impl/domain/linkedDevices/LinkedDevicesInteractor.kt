package io.paritytech.polkadotapp.feature_settings_impl.domain.linkedDevices

import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import kotlinx.coroutines.flow.Flow
import uniffi.truapi.PairedHost
import javax.inject.Inject

class LinkedDevicesInteractor @Inject constructor(
    private val pairedHosts: PairedHosts
) {
    fun observeLinkedDevices(): Flow<List<PairedHost>> {
        return pairedHosts.observe()
    }
}
