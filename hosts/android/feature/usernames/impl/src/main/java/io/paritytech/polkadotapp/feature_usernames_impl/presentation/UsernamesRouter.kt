package io.paritytech.polkadotapp.feature_usernames_impl.presentation

import io.paritytech.polkadotapp.common.presentation.navigation.ReturnableRouter
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.claim.ClaimUsernamePayload

interface UsernamesRouter : ReturnableRouter {
    fun openCreateWallet()

    fun openWriteDownPhrase()

    fun openMain()

    fun openRecoverOptions()

    fun openClaimUsername(payload: ClaimUsernamePayload)

    fun openRegistrationQueue()

    fun openClaimUnavailable()

    fun openIntegrityFailed()

    fun openTermsOfUse()

    fun openPrivacyPolicy()

    fun openDownloadsPage()
}
