package io.paritytech.polkadotapp.feature_products_impl.presentation.crossProductProof

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.domain.model.asUtf8OrHex
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.asDisplayString
import io.paritytech.polkadotapp.feature_products_impl.domain.crossProductProof.CrossProductProofContext
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.truapi.ProductId
import javax.inject.Inject

@HiltViewModel
class CrossProductProofViewModel @Inject constructor(
    private val router: ProductsRouter,
    private val context: CrossProductProofContext,
) : BaseViewModel() {
    val state: StateFlow<CrossProductProofUiState>
        field = MutableStateFlow(
            CrossProductProofUiState(
                callingProduct = context.callingProduct,
                onBehalfOf = context.onBehalfOf,
                suffix = context.suffix.asDisplayString(),
                message = context.message.asUtf8OrHex(),
            )
        )

    init {
        context.markShown()
    }

    fun onApproveClicked() = launchUnit {
        context.answer(CrossProductProofContext.Decision.Approved)
        router.back()
    }

    fun onRejectClicked() = launchUnit {
        context.dismiss()
        router.back()
    }

    override fun onCleared() {
        super.onCleared()
        context.dismiss()
    }
}

data class CrossProductProofUiState(
    val callingProduct: ProductId,
    val onBehalfOf: ProductId,
    val suffix: String,
    val message: String,
)
