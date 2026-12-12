package io.paritytech.polkadotapp.feature_usernames_impl.presentation

import io.paritytech.polkadotapp.common.presentation.navigation.ReturnableRouter

interface UsernamesRouter : ReturnableRouter {
    fun openCreateWallet()

    fun openWriteDownPhrase()

    fun openMain()

    fun openRecoverOptions()

    fun openRegistrationQueue()

    fun openClaimUnavailable()

    fun openIntegrityFailed()

    fun openTermsOfUse()

    fun openPrivacyPolicy()

    fun openDownloadsPage()
}
