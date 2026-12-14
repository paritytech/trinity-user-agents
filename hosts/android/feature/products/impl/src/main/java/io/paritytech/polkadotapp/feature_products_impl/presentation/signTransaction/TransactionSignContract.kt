package io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction

import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.asDisplayString
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningAccount
import kotlinx.coroutines.flow.StateFlow
import uniffi.truapi.ImageReference
import uniffi.truapi.ProductId

interface TransactionSignContract {
    val state: StateFlow<LoadingState<TransactionSignUiState>>

    fun onApproveClicked()

    fun onRejectClicked()

    fun onDetailsClicked()

    fun onBackFromDetailsClicked()
}

sealed interface SigningContent {
    data class Transaction(val callName: String, val detailsJson: String) : SigningContent
    class RawMessage(val hexData: String) : SigningContent
    class VrfTranscript(val transcriptLabel: String, val itemsText: String) : SigningContent
}

sealed interface SigningAccountUi {
    data class Product(val productId: ProductId, val derivationIndex: String) : SigningAccountUi
    data object IdentityAccount : SigningAccountUi
}

/** Where the requester's icon loads from. */
sealed interface RequesterIcon {
    data class Url(val url: String) : RequesterIcon

    /** A Bulletin image, which the core loads and checks. */
    data class Bulletin(val reference: ImageReference) : RequesterIcon
}

data class TransactionSignUiState(
    val requesterName: String,
    val requesterIcon: RequesterIcon?,
    val content: SigningContent,
    val signingAccount: SigningAccountUi,
    val signing: Boolean = false,
    val showingDetails: Boolean = false,
)

fun SigningAccount.toUi(): SigningAccountUi = when (this) {
    is SigningAccount.Product -> SigningAccountUi.Product(
        productId = accountId.productId,
        derivationIndex = accountId.index.asDisplayString(),
    )

    SigningAccount.IdentityAccount -> SigningAccountUi.IdentityAccount
}
