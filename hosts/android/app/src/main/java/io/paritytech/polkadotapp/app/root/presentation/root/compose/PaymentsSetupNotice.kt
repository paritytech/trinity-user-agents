package io.paritytech.polkadotapp.app.root.presentation.root.compose

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.tooling.preview.Preview
import io.paritytech.polkadotapp.common.R as RCommon

@Composable
fun PaymentsSetupNotice(
    isVisible: Boolean,
    onDismissClick: () -> Unit,
) {
    AnimatedVisibility(visible = isVisible, enter = TopNoticeEnter, exit = TopNoticeExit) {
        TopNotice(
            message = stringResource(RCommon.string.payments_setup_notice_message),
            onCloseClick = onDismissClick,
        )
    }
}

@Preview
@Composable
private fun PaymentsSetupNoticePreview() {
    TopNotices(modifier = Modifier.fillMaxSize()) {
        PaymentsSetupNotice(isVisible = true, onDismissClick = {})
    }
}
