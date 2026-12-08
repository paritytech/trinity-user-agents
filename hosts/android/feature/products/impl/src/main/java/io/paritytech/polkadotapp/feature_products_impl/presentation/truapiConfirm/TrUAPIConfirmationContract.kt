package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import androidx.annotation.StringRes
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import kotlinx.collections.immutable.ImmutableList
import kotlinx.coroutines.flow.StateFlow
import uniffi.truapi.ProductId

interface TrUAPIConfirmationContract {
    val state: StateFlow<LoadingState<TrUAPIConfirmationUiState>>

    fun onApproveClicked()

    fun onApproveAutomaticallyClicked()

    fun onRejectClicked()
}

data class TrUAPIConfirmationUiState(
    @StringRes val titleRes: Int,
    val productId: ProductId,
    val details: ImmutableList<TrUAPIConfirmationDetail>,
    val allowsAutomaticUploads: Boolean = false,
)

data class TrUAPIConfirmationDetail(
    @StringRes val labelRes: Int,
    val value: DetailValue,
)

sealed interface DetailValue {
    class Text(val text: String) : DetailValue
    class Resource(@StringRes val res: Int) : DetailValue
    class FormattedResource(@StringRes val res: Int, val arguments: List<String>) : DetailValue
}
