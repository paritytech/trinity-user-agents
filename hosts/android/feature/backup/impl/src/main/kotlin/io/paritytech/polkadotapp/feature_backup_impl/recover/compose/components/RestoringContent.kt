package io.paritytech.polkadotapp.feature_backup_impl.recover.compose.components

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.progress.LoadingScreenState
import io.paritytech.polkadotapp.design.theme.PolkadotTheme

private val RESTORING_CONTENT_HEIGHT = 350.dp

@Composable
fun RestoringContent() {
    LoadingScreenState(
        modifier = Modifier
            .fillMaxWidth()
            .height(RESTORING_CONTENT_HEIGHT)
            .padding(PolkadotTheme.spacings.extraLarge),
    )
}
