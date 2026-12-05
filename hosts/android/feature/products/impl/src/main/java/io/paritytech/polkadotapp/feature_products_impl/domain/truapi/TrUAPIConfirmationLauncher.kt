package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningPrompts
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductIconUrlLookup
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import javax.inject.Inject
import javax.inject.Singleton

/**
 * One in-flight confirmation and the answer the core is waiting on.
 *
 * The core awaits [TrUAPIConfirmation] decisions on a blocking-pool thread, and
 * suspending there does not stall other TrUAPI traffic, so the prompt may stay
 * open for as long as the user takes.
 */
class TrUAPIConfirmationContext(val confirmation: TrUAPIConfirmation.Prompt) : HostPrompt<Boolean>(dismissed = false)

@Singleton
class TrUAPIConfirmationPrompts @Inject constructor(
    private val productsRouter: ProductsRouter,
) : HostPrompts<TrUAPIConfirmationContext>() {
    override suspend fun open(prompt: TrUAPIConfirmationContext) = productsRouter.openTrUAPIConfirmation()
}

/** Opens the confirmation prompt for a core-initiated action and awaits the user's decision. */
class TrUAPIConfirmationLauncher @Inject constructor(
    private val prompts: TrUAPIConfirmationPrompts,
    private val signingPrompts: SigningPrompts,
    private val productIconUrlLookup: ProductIconUrlLookup,
) {
    suspend fun awaitDecision(confirmation: TrUAPIConfirmation): Boolean = when (confirmation) {
        // The app's own signing sheet, so a core-initiated signature is reviewed the
        // same way a native one is, decoded call and all.
        is TrUAPIConfirmation.Signing -> signingPrompts.show(
            TrUAPISigningContext(
                requesterName = confirmation.requesterProductId?.value ?: "host",
                requesterIconUrl = confirmation.requesterProductId?.let { productIconUrlLookup.iconUrlOf(it) }.orEmpty(),
                signingRequestBody = confirmation.request,
                signingAccount = confirmation.account,
            )
        ).await()

        is TrUAPIConfirmation.Prompt -> prompts.show(TrUAPIConfirmationContext(confirmation)).await()
    }
}
