package io.paritytech.polkadotapp.feature_chats_impl.domain.devices

import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.domain.model.requireX25519PublicKey
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_chats_api.domain.devices.OurDevicesProvider
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.feature_statement_store_api.domain.OurDeviceKeypairProvider
import io.paritytech.polkadotapp.feature_statement_store_api.domain.models.DeviceInfo
import kotlinx.coroutines.flow.first
import javax.inject.Inject

class RealOurDevicesProvider @Inject constructor(
    private val accountRepository: AccountRepository,
    private val ourDeviceKeypairProvider: OurDeviceKeypairProvider,
    private val pairedHosts: PairedHosts,
) : OurDevicesProvider {
    override suspend fun getOurDevices(): List<DeviceInfo> {
        val walletAccount = accountRepository.getWalletAccount()
        val mobile = DeviceInfo(
            statementAccountId = walletAccount.defaultAccountId(),
            encryptionPublicKey = ourDeviceKeypairProvider.publicKey(),
        )

        val desktops = pairedHosts.observe().first().map { host ->
            DeviceInfo(
                statementAccountId = host.peer.statementAccountId.intoAccountId(),
                encryptionPublicKey = host.peer.encryptionPublicKey.requireX25519PublicKey(),
            )
        }

        return listOf(mobile) + desktops
    }
}
