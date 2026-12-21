package io.paritytech.polkadotapp.app.root.navigation.username

import io.paritytech.polkadotapp.app.R
import io.paritytech.polkadotapp.app.root.navigation.BaseNavigator
import io.paritytech.polkadotapp.app.root.navigation.LegalUrls
import io.paritytech.polkadotapp.app.root.navigation.NavigationHolder
import io.paritytech.polkadotapp.common.presentation.BrowserNavigator
import io.paritytech.polkadotapp.common.utils.toPayloadBundle
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.UsernamesRouter
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.claim.ClaimUsernamePayload
import javax.inject.Inject
import io.paritytech.polkadotapp.common.R as RCommon

class UsernameNavigator @Inject constructor(
    navigationHolder: NavigationHolder,
    private val browserNavigator: BrowserNavigator
) : BaseNavigator(navigationHolder), UsernamesRouter {
    override fun openMain() {
        performNavigation(R.id.action_global_to_main_graph)
    }

    override fun openCreateWallet() {
        performNavigation(
            cases = arrayOf(
                R.id.claimUsernameFragment to R.id.action_claim_username_to_createWalletFragment,
                R.id.minimalOnboardingFragment to R.id.action_minimal_onboarding_to_createWalletFragment
            )
        )
    }

    override fun openWriteDownPhrase() {
        performNavigation(
            cases = arrayOf(
                R.id.claimUsernameFragment to R.id.action_claim_username_to_writeDownPhraseFragment,
                R.id.minimalOnboardingFragment to R.id.action_minimal_onboarding_to_writeDownPhraseFragment
            )
        )
    }

    override fun openRecoverOptions() {
        performNavigation(
            cases = arrayOf(
                R.id.claimUsernameFragment to R.id.action_claim_username_to_recoverOptionsBottomSheet,
                R.id.minimalOnboardingFragment to R.id.action_minimal_onboarding_to_recoverOptionsBottomSheet
            )
        )
    }

    override fun openClaimUsername(payload: ClaimUsernamePayload) {
        performNavigation(
            R.id.action_minimal_onboarding_to_claimUsernameFragment,
            args = payload.toPayloadBundle(ClaimUsernamePayload.KEY)
        )
    }

    override fun openRegistrationQueue() {
        performNavigationToGraph(
            actionId = R.id.action_global_to_registration_queue,
            graphId = R.id.claim_username_graph,
            startDestinationId = R.id.registrationQueueFragment
        )
    }

    override fun openClaimUnavailable() {
        performNavigationToGraph(
            actionId = R.id.action_global_to_claim_unavailable,
            graphId = R.id.claim_username_graph,
            startDestinationId = R.id.claimUnavailableFragment
        )
    }

    override fun openIntegrityFailed() {
        performNavigationToGraph(
            actionId = R.id.action_global_to_integrity_failed,
            graphId = R.id.claim_username_graph,
            startDestinationId = R.id.integrityFailedFragment
        )
    }

    override fun openTermsOfUse() {
        browserNavigator.open(LegalUrls.TERMS_OF_USE)
    }

    override fun openPrivacyPolicy() {
        browserNavigator.open(LegalUrls.PRIVACY_POLICY)
    }

    override fun openDownloadsPage() {
        browserNavigator.open(RCommon.string.polkadot_downloads_address)
    }
}
