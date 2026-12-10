package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer

import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.AccountSecretsStorage
import io.paritytech.polkadotapp.feature_account_api.data.storage.accountSecrets.requireMetaAccountPassphrase
import javax.inject.Inject

interface DeviceTransferSeedProvider {
    suspend fun get(): Result<DeviceTransferSeed>
}

class RealDeviceTransferSeedProvider @Inject constructor(
    private val accountRepository: AccountRepository,
    private val accountSecretsStorage: AccountSecretsStorage,
) : DeviceTransferSeedProvider {
    override suspend fun get(): Result<DeviceTransferSeed> = runCancellableCatching {
        val walletAccount = accountRepository.getWalletAccount()
        val mnemonic = accountSecretsStorage.requireMetaAccountPassphrase(walletAccount.id)

        DeviceTransferSeed.fromEntropy(mnemonic.entropy)
    }
}
