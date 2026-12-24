package io.paritytech.polkadotapp.feature_usernames_api.domain.usecase

import io.paritytech.polkadotapp.common.domain.model.AccountId
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import kotlinx.coroutines.flow.Flow

interface ObservePeerUsernameUseCase {
    operator fun invoke(accountId: AccountId): Flow<Username?>
}
