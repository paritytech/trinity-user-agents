package io.paritytech.polkadotapp.feature_settings_impl.domain.interactors

import io.paritytech.polkadotapp.feature_backup_api.domain.ExistingPasskeyVerificationMethod
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatusService
import io.paritytech.polkadotapp.tools_authentication_api.domain.BiometricsService
import kotlinx.coroutines.flow.Flow
import javax.inject.Inject

interface BackupStatusInteractor {
    fun observeStatus(): Flow<Result<WalletBackupStatus>>

    suspend fun passkeyVerificationMethod(): ExistingPasskeyVerificationMethod

    suspend fun checkPasskeyOnRequest(): Result<Boolean>

    suspend fun performOneTimeAuthentication(): Result<Unit>
}

class RealBackupStatusInteractor @Inject constructor(
    private val walletBackupStatusService: WalletBackupStatusService,
    private val biometricsService: BiometricsService,
) : BackupStatusInteractor {
    override fun observeStatus(): Flow<Result<WalletBackupStatus>> = walletBackupStatusService.observeStatus()

    override suspend fun passkeyVerificationMethod(): ExistingPasskeyVerificationMethod =
        walletBackupStatusService.passkeyVerificationMethod()

    override suspend fun checkPasskeyOnRequest(): Result<Boolean> = walletBackupStatusService.checkPasskey()

    override suspend fun performOneTimeAuthentication(): Result<Unit> =
        biometricsService.performOneTimeAuthentication()
}
