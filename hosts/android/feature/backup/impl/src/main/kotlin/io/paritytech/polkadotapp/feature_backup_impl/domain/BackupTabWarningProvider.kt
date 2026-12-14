package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.paritytech.polkadotapp.common.presentation.tabs.BottomTab
import io.paritytech.polkadotapp.common.presentation.tabs.TabWarningProvider
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatusService
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import javax.inject.Inject

class BackupTabWarningProvider @Inject constructor(
    private val statusService: WalletBackupStatusService,
) : TabWarningProvider {
    override val tab: BottomTab = BottomTab.SETTINGS

    override fun observeWarning(): Flow<Boolean> {
        return statusService.observeStatus().map { status -> status.getOrNull() is WalletBackupStatus.PasskeyMissing }
    }
}
