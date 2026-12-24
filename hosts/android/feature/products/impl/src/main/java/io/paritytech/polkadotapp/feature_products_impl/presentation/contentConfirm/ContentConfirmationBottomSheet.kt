package io.paritytech.polkadotapp.feature_products_impl.presentation.contentConfirm

import android.os.Bundle
import android.view.View
import androidx.compose.runtime.Composable
import androidx.fragment.app.viewModels
import dagger.hilt.android.AndroidEntryPoint
import io.paritytech.polkadotapp.common.presentation.screens.BaseComposeBottomSheet
import io.paritytech.polkadotapp.common.utils.observeWhenStarted
import io.paritytech.polkadotapp.design.utils.SensitiveScreenEffect
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.compose.TransactionSignScreen

@AndroidEntryPoint
class ContentConfirmationBottomSheet : BaseComposeBottomSheet<ContentConfirmationViewModel>() {
    override val viewModel: ContentConfirmationViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        isCancelable = false
        bottomSheetBehavior?.isDraggable = false
    }

    override fun onViewCreated(view: View, savedInstanceState: Bundle?) {
        super.onViewCreated(view, savedInstanceState)

        viewModel.answered.observeWhenStarted { viewModel.close() }
    }

    @Composable
    override fun Screen() {
        SensitiveScreenEffect()
        TransactionSignScreen(viewModel)
    }
}
