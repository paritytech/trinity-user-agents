package io.paritytech.polkadotapp.feature_products_impl.domain.crossProductProof

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import uniffi.truapi.ProductId

class CrossProductProofContext(
    val callingProduct: ProductId,
    val onBehalfOf: ProductId,
    val suffix: DerivationIndex32,
    val message: DataByteArray,
) : HostPrompt<CrossProductProofContext.Decision>(dismissed = Decision.Rejected) {
    sealed interface Decision {
        data object Approved : Decision
        data object Rejected : Decision
    }
}
