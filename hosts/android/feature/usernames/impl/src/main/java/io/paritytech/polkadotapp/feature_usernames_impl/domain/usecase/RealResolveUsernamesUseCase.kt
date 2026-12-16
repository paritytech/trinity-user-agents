package io.paritytech.polkadotapp.feature_usernames_impl.domain.usecase

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.feature_dotns_gateway_api.data.repository.DotNsGatewayRepository
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.preferredUsername
import io.paritytech.polkadotapp.feature_usernames_api.domain.usecase.ResolveUsernamesUseCase
import javax.inject.Inject

class RealResolveUsernamesUseCase @Inject constructor(
    private val dotNsGatewayRepository: DotNsGatewayRepository,
) : ResolveUsernamesUseCase {
    override suspend fun invoke(accountIds: Collection<AccountId>): Result<Map<AccountId, Username?>> {
        return dotNsGatewayRepository.getAccountNames(accountIds)
            .map { namesByAccount ->
                accountIds.associateWith { accountId -> namesByAccount[accountId]?.preferredUsername() }
            }
    }
}
