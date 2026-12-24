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

val NovaIcons.DottedCross: ImageVector by lazy(LazyThreadSafetyMode.NONE) {
    dottedIllustration(
        name = "DottedCross",
        dotRadius = 3.3f,
        dotCenters = listOf(
            Offset(13.69f, 13.69f),
            Offset(66.31f, 13.69f),
            Offset(22.46f, 22.46f),
            Offset(57.54f, 22.46f),
            Offset(31.23f, 31.23f),
            Offset(48.77f, 31.23f),
            Offset(40f, 40f),
            Offset(48.77f, 48.77f),
            Offset(31.23f, 48.77f),
            Offset(57.54f, 57.54f),
            Offset(22.46f, 57.54f),
            Offset(66.31f, 66.31f),
            Offset(13.69f, 66.31f)
        )
    )
}

@Preview(showBackground = true)
@Composable
private fun DottedCrossPreview() {
    Box(modifier = Modifier.padding(12.dp)) {
        Image(imageVector = NovaIcons.DottedCross, contentDescription = null)
    }
}
