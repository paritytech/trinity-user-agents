package io.paritytech.polkadotapp.feature_backup_impl.domain

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_backup_api.domain.ExistingPasskeyVerificationMethod
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatusService
import kotlinx.coroutines.launch
import javax.inject.Inject

class PasskeyPresenceCheck @Inject constructor(
    private val walletBackupStatusService: WalletBackupStatusService,
) : AppInitializer {
    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> {
        scope.launch { checkPasskeySilently().logFailure("Launch passkey check failed") }

        return Result.success(Unit)
    }

    private suspend fun checkPasskeySilently(): Result<Unit> {
        val method = walletBackupStatusService.passkeyVerificationMethod()
        if (method != ExistingPasskeyVerificationMethod.Silent) return Result.success(Unit)

        return walletBackupStatusService.checkPasskey().map { }
    }
}
