package io.paritytech.polkadotapp.feature_settings_impl.domain.interactors

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.di.modules.ProcessScope
import io.paritytech.polkadotapp.feature_backup_api.domain.ExistingPasskeyVerificationMethod
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatus
import io.paritytech.polkadotapp.feature_backup_api.domain.WalletBackupStatusService
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.BackupProgress
import io.paritytech.polkadotapp.feature_coinage_api.domain.service.CoinageBackupService
import io.paritytech.polkadotapp.tools_authentication_api.domain.BiometricsService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import javax.inject.Inject

interface BackupStatusInteractor {
    fun observeStatus(): Flow<Result<WalletBackupStatus>>

    suspend fun passkeyVerificationMethod(): ExistingPasskeyVerificationMethod

    suspend fun checkPasskeyOnRequest(): Result<Boolean>

    suspend fun performOneTimeAuthentication(): Result<Unit>

    fun observeBackupProgress(): Flow<BackupProgress>

    fun startDeepSearch()

    fun markBackupCompleted()
}

class RealBackupStatusInteractor @Inject constructor(
    private val walletBackupStatusService: WalletBackupStatusService,
    private val biometricsService: BiometricsService,
    private val coinageBackupService: CoinageBackupService,
    @ProcessScope processScope: CoroutineScope,
) : BackupStatusInteractor {
    private val backupScope = ComputationalScope(processScope)

    override fun observeStatus(): Flow<Result<WalletBackupStatus>> = walletBackupStatusService.observeStatus()

    override suspend fun passkeyVerificationMethod(): ExistingPasskeyVerificationMethod =
        walletBackupStatusService.passkeyVerificationMethod()

    override suspend fun checkPasskeyOnRequest(): Result<Boolean> = walletBackupStatusService.checkPasskey()

    override suspend fun performOneTimeAuthentication(): Result<Unit> =
        biometricsService.performOneTimeAuthentication()

    override fun observeBackupProgress(): Flow<BackupProgress> = coinageBackupService.subscribeProgress()

    override fun startDeepSearch() = with(backupScope) { coinageBackupService.deepSearch() }

    override fun markBackupCompleted() = with(backupScope) { coinageBackupService.markAsCompleted() }
}
