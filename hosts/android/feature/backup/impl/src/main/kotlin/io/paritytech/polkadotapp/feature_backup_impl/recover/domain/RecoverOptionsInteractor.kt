package io.paritytech.polkadotapp.feature_backup_impl.recover.domain

import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.feature_backup_impl.domain.InitWalletUseCase
import io.paritytech.polkadotapp.feature_backup_impl.domain.NewWallet
import io.paritytech.polkadotapp.feature_backup_impl.domain.ScreenLockNotSetError
import io.paritytech.polkadotapp.tools_authentication_api.domain.DeviceLockStatus
import io.paritytech.polkadotapp.tools_backup_api.domain.WalletPasskeysService
import javax.inject.Inject

class RecoverOptionsInteractor @Inject constructor(
    private val walletPasskeysService: WalletPasskeysService,
    private val initWallet: InitWalletUseCase,
    private val deviceLockStatus: DeviceLockStatus,
) {
    fun isPasskeyRestoreAvailable(): Boolean = walletPasskeysService.isAvailable()

    suspend fun restoreFromPasskey(): Result<Unit> {
        if (!deviceLockStatus.isDeviceSecure()) return Result.failure(ScreenLockNotSetError)

        return walletPasskeysService.recoverWalletFromPasskey()
            .flatMap { initWallet(NewWallet.FromPasskey(it)) }
    }
}
