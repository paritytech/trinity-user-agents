package io.paritytech.polkadotapp.feature_usernames_impl.presentation

import io.paritytech.polkadotapp.common.presentation.navigation.ReturnableRouter
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.InstallationCheckRouter

interface UsernamesRouter : ReturnableRouter, InstallationCheckRouter {
    fun openCreateWallet()

    fun openWriteDownPhrase()

    fun openRecoverOptions()

    fun openRegistrationQueue()

    fun openClaimUnavailable()

    fun openIntegrityFailed()

    fun openTermsOfUse()

    fun openPrivacyPolicy()

    fun openDownloadsPage()
}
