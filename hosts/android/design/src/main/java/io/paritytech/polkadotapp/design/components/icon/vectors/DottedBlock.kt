package io.paritytech.polkadotapp.design.components.icon.vectors

import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.icon.NovaIcons

val NovaIcons.DottedBlock: ImageVector by lazy(LazyThreadSafetyMode.NONE) {
    dottedIllustration(
        name = "DottedBlock",
        dotRadius = 3.3f,
        dotCenters = listOf(
            Offset(71.572f, 40f),
            Offset(70.0268f, 49.7563f),
            Offset(65.5423f, 58.5576f),
            Offset(58.5576f, 65.5423f),
            Offset(49.7563f, 70.0268f),
            Offset(40f, 71.572f),
            Offset(30.2437f, 70.0268f),
            Offset(21.4424f, 65.5423f),
            Offset(14.4577f, 58.5576f),
            Offset(9.9732f, 49.7563f),
            Offset(8.428f, 40f),
            Offset(9.9732f, 30.2437f),
            Offset(14.4577f, 21.4424f),
            Offset(21.4424f, 14.4577f),
            Offset(30.2437f, 9.9732f),
            Offset(40f, 8.428f),
            Offset(49.7563f, 9.9732f),
            Offset(58.5576f, 14.4577f),
            Offset(65.5423f, 21.4424f),
            Offset(70.0268f, 30.2437f),
            Offset(25.968f, 25.968f),
            Offset(32.984f, 32.984f),
            Offset(40f, 40f),
            Offset(47.016f, 47.016f),
            Offset(54.032f, 54.032f)
        )
    )
}

@Preview(showBackground = true)
@Composable
private fun DottedBlockPreview() {
    Box(modifier = Modifier.padding(12.dp)) {
        Image(imageVector = NovaIcons.DottedBlock, contentDescription = null)
    }
}
