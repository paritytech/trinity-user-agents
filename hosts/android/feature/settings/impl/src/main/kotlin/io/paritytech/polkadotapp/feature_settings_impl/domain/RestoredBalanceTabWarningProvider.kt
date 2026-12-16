package io.paritytech.polkadotapp.feature_settings_impl.domain

import io.paritytech.polkadotapp.common.presentation.tabs.BottomTab
import io.paritytech.polkadotapp.common.presentation.tabs.TabWarningProvider
import io.paritytech.polkadotapp.feature_coinage_api.domain.service.CoinageBackupService
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import javax.inject.Inject

class RestoredBalanceTabWarningProvider @Inject constructor(
    private val coinageBackupService: CoinageBackupService,
) : TabWarningProvider {
    override val tab: BottomTab = BottomTab.SETTINGS

    override fun observeWarning(): Flow<Boolean> {
        return coinageBackupService.subscribeProgress().map { progress -> progress.isRestoredBalancePending() }
    }
}
