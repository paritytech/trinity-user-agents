package io.paritytech.polkadotapp.feature_backup_impl.domain.createWallet

import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.feature_backup_impl.domain.InitWalletUseCase
import io.paritytech.polkadotapp.feature_backup_impl.domain.NewWallet
import io.paritytech.polkadotapp.feature_backup_impl.domain.ScreenLockNotSetError
import io.paritytech.polkadotapp.tools_authentication_api.domain.DeviceLockStatus
import io.paritytech.polkadotapp.tools_backup_api.domain.WalletPasskeysService
import javax.inject.Inject

class CreateWalletInteractor @Inject constructor(
    private val walletPasskeysService: WalletPasskeysService,
    private val initWallet: InitWalletUseCase,
    private val deviceLockStatus: DeviceLockStatus,
) {
    fun isScreenLockSet(): Boolean = deviceLockStatus.isDeviceSecure()

    suspend fun createPasskeyWallet(): Result<Unit> {
        if (!isScreenLockSet()) return Result.failure(ScreenLockNotSetError)

        return walletPasskeysService.createWalletPasskey()
            .flatMap { initWallet(NewWallet.FromPasskey(it)) }
    }
}
