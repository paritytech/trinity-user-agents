package io.paritytech.polkadotapp.feature_products_impl.domain.resourceAllocationRequest

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts
import io.paritytech.polkadotapp.feature_products_api.domain.accountsProtocol.ApAllocatableResource
import io.paritytech.polkadotapp.feature_products_api.domain.accountsProtocol.ApAllocationOutcome
import io.paritytech.polkadotapp.feature_products_api.domain.accountsProtocol.OnExistingAllowancePolicy
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton

/**
 * Hand-off between the product that asked for resources and the prompt that both confirms and performs the
 * allocation. The prompt owns the work, so the outcomes - not just the user's answer - travel back through here.
 */
class ResourceAllocationRequestContext(
    val productId: ProductId,
    val resources: List<ApAllocatableResource>,
    val onExisting: OnExistingAllowancePolicy,
) : HostPrompt<List<ApAllocationOutcome>>(dismissed = resources.map { ApAllocationOutcome.NotAvailable }) {
    fun answerAll(outcome: ApAllocationOutcome) = answer(resources.map { outcome })
}

@Singleton
class ResourceAllocationRequestPrompts @Inject constructor(
    private val productsRouter: ProductsRouter,
) : HostPrompts<ResourceAllocationRequestContext>() {
    override suspend fun open(prompt: ResourceAllocationRequestContext) =
        productsRouter.openResourceAllocationRequestPrompt()
}
