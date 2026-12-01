package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import androidx.annotation.StringRes
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import kotlinx.collections.immutable.ImmutableList
import kotlinx.coroutines.flow.StateFlow
import uniffi.truapi.ProductId

interface TrUAPIConfirmationContract {
    val state: StateFlow<LoadingState<TrUAPIConfirmationUiState>>

    fun onApproveClicked()

    fun onRejectClicked()
}

/** [closeOnly] shows a single close button, for a review whose answer the core ignores. */
data class TrUAPIConfirmationUiState(
    @StringRes val titleRes: Int,
    val productId: ProductId,
    val details: ImmutableList<TrUAPIConfirmationDetail>,
    val closeOnly: Boolean = false,
)

data class TrUAPIConfirmationDetail(
    @StringRes val labelRes: Int,
    val value: DetailValue,
)

sealed interface DetailValue {
    class Text(val text: String) : DetailValue
    class Resource(@StringRes val res: Int) : DetailValue
}
