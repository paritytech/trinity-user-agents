package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.feature_backup_impl.data.WalletBackupStore
import javax.inject.Inject

class RecordPasskeyPresenceUseCase @Inject constructor(
    private val walletBackupStore: WalletBackupStore,
    private val timeProvider: TimeProvider,
) {
    suspend operator fun invoke(exists: Boolean): Result<Unit> {
        val check = PasskeyCheck(exists, timeProvider.now())

        return walletBackupStore.recordPasskeyCheck(check)
    }
}
