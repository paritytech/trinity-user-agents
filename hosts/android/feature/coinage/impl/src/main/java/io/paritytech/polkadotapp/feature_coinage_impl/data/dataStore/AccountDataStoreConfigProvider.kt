package io.paritytech.polkadotapp.feature_coinage_impl.data.dataStore

import io.paritytech.polkadotapp.common.domain.model.hexToDataByteArray
import io.paritytech.polkadotapp.common.utils.HexString
import io.paritytech.polkadotapp.feature_revive_api.EvmAccountId
import io.paritytech.polkadotapp.tools_remoteconfig_api.RemoteConfigService
import io.paritytech.polkadotapp.tools_remoteconfig_api.getJsonObject
import io.paritytech.polkadotapp.tools_remoteconfig_api.getSyncedJsonObject
import uniffi.truapi.CoreRemoteConfig
import javax.inject.Inject

interface AccountDataStoreConfigProvider {
    suspend fun contractAddress(): Result<EvmAccountId>

    suspend fun lastKnownContractAddress(): Result<EvmAccountId>
}

class RemoteConfigAccountDataStoreConfigProvider @Inject constructor(
    private val remoteConfigService: RemoteConfigService,
) : AccountDataStoreConfigProvider {
    override suspend fun contractAddress(): Result<EvmAccountId> {
        return remoteConfigService.getSyncedJsonObject<AccountDataStoreConfigRemote>(CoreRemoteConfig.ACCOUNT_DATA_STORE_CONFIG)
            .toContractAddress()
    }

    override suspend fun lastKnownContractAddress(): Result<EvmAccountId> {
        return remoteConfigService.getJsonObject<AccountDataStoreConfigRemote>(CoreRemoteConfig.ACCOUNT_DATA_STORE_CONFIG)
            .toContractAddress()
    }

    private fun Result<AccountDataStoreConfigRemote>.toContractAddress(): Result<EvmAccountId> =
        mapCatching { it.contractAddress.hexToDataByteArray() }
}

internal class AccountDataStoreConfigRemote(
    val contractAddress: HexString,
)
