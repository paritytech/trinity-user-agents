package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import androidx.annotation.StringRes
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import kotlinx.collections.immutable.ImmutableList
import kotlinx.coroutines.flow.StateFlow
import uniffi.truapi.ProductId
import kotlin.time.Instant

interface TrUAPIConfirmationContract {
    val state: StateFlow<LoadingState<TrUAPIConfirmationUiState>>

    fun onApproveClicked()

    fun onRejectClicked()
}

data class TrUAPIConfirmationUiState(
    @StringRes val titleRes: Int,
    val productId: ProductId,
    val details: ImmutableList<TrUAPIConfirmationDetail>,
    val closeOnly: Boolean,
)

data class TrUAPIConfirmationDetail(
    @StringRes val labelRes: Int,
    val value: DetailValue,
)

sealed interface DetailValue {
    data class Text(val text: String) : DetailValue
    data class Resource(@StringRes val res: Int) : DetailValue
    data class DateTime(val time: Instant) : DetailValue
}
