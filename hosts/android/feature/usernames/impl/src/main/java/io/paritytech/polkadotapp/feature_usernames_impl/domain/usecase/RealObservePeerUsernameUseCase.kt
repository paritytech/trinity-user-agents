package io.paritytech.polkadotapp.feature_usernames_impl.domain.usecase

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.preferredUsername
import io.paritytech.polkadotapp.feature_usernames_api.domain.usecase.ObservePeerUsernameUseCase
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map
import javax.inject.Inject

class RealObservePeerUsernameUseCase @Inject constructor(
    private val dotNsGatewayRepository: DotNsGatewayRepository,
) : ObservePeerUsernameUseCase {
    override fun invoke(accountId: AccountId): Flow<Username?> {
        return dotNsGatewayRepository.observeAccountNames(accountId)
            .map { names -> names?.preferredUsername() }
    }
}
