package io.paritytech.polkadotapp.feature_products_api.model.signing

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts
import javax.inject.Inject
import javax.inject.Singleton

/** The signing sheet, shared by every caller that asks the user to sign. */
@Singleton
class SigningPrompts @Inject constructor(
    private val signingRouter: SigningRouter,
) : HostPrompts<SigningContext>() {
    override suspend fun open(prompt: SigningContext) = signingRouter.openSignTransaction()
}
