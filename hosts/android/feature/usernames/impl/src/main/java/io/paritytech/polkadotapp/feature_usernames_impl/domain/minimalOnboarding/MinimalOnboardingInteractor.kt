package io.paritytech.polkadotapp.feature_usernames_impl.domain.minimalOnboarding

import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.AccountOnboardingStatus
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.Username
import io.paritytech.polkadotapp.feature_usernames_impl.domain.interactor.UsernamesClaimInteractor
import io.paritytech.polkadotapp.feature_usernames_impl.domain.model.ClaimUsernameOutcome
import io.paritytech.polkadotapp.feature_usernames_impl.domain.model.UsernameAvailabilityState
import kotlinx.coroutines.flow.Flow
import javax.inject.Inject

interface MinimalOnboardingInteractor {
    suspend fun checkName(name: String): Result<UsernameAvailabilityState>

    suspend fun hasAccount(): Boolean

    fun canCreatePasskeyWallet(): Boolean

    suspend fun markAccountNew()

    suspend fun claim(name: String, digits: String): ClaimUsernameOutcome

    fun observeOnboardingStatus(): Flow<AccountOnboardingStatus>
}

class RealMinimalOnboardingInteractor @Inject constructor(
    private val claimInteractor: UsernamesClaimInteractor
) : MinimalOnboardingInteractor {
    override suspend fun checkName(name: String): Result<UsernameAvailabilityState> =
        with(StalenessReportCollector.NoOp) {
            claimInteractor.checkUsernameAvailable(Username.fromParts(name, null))
        }

    override suspend fun hasAccount(): Boolean = claimInteractor.areAccountsInitialized()

    override fun canCreatePasskeyWallet(): Boolean = claimInteractor.isPasskeyWalletAvailable()

    override suspend fun markAccountNew() = claimInteractor.saveIsNewAccount()

    override suspend fun claim(name: String, digits: String): ClaimUsernameOutcome =
        claimInteractor.claimUsername(Username.fromParts(name, null), digits)

    override fun observeOnboardingStatus(): Flow<AccountOnboardingStatus> =
        claimInteractor.observeAccountOnboardingStatus()
}
