package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import androidx.annotation.StringRes
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import kotlinx.collections.immutable.ImmutableList
import kotlinx.coroutines.flow.StateFlow
import uniffi.truapi.ProductId
import kotlin.time.Instant
import io.paritytech.polkadotapp.common.R as RCommon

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
    @StringRes val descriptionRes: Int? = null,
    @StringRes val approveRes: Int = RCommon.string.truapi_confirm_approve,
    @StringRes val rejectRes: Int = RCommon.string.truapi_confirm_reject,
    val requesterName: String? = null,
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
