package io.paritytech.polkadotapp.feature_sso_impl.deeplink

import android.net.Uri
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.deeplink.DeepLinkHandler
import io.paritytech.polkadotapp.common.presentation.deeplink.DeeplinkProcessingOutcome
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.common.utils.isEnabled
import io.paritytech.polkadotapp.feature_account_api.data.repository.AccountRepository
import io.paritytech.polkadotapp.feature_account_api.data.repository.awaitAccountsInitialized
import io.paritytech.polkadotapp.feature_sso_impl.SsoRouter
import io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest.PairRequestPayload
import javax.inject.Inject

internal class PairDeepLinkHandler @Inject constructor(
    private val accountRepository: AccountRepository,
    private val ssoRouter: SsoRouter,
) : DeepLinkHandler {
    override suspend fun canHandle(data: Uri): Boolean {
        return FeatureOption.LINKED_DEVICES.isEnabled &&
            data.scheme == DeepLinkHandler.APP_SCHEME &&
            data.host == PAIR_HOST
    }

    context(scope: ComputationalScope)
    override suspend fun handle(data: Uri): Result<DeeplinkProcessingOutcome> {
        accountRepository.awaitAccountsInitialized()

        return Result.success(
            DeeplinkProcessingOutcome.Navigate {
                ssoRouter.openPairRequest(PairRequestPayload(data.toString()))
            }
        )
    }

    private companion object {
        const val PAIR_HOST = "pair"
    }
}
