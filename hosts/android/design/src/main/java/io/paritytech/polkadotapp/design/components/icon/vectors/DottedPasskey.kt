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

val NovaIcons.DottedPasskey: ImageVector by lazy(LazyThreadSafetyMode.NONE) {
    dottedIllustration(
        name = "DottedPasskey",
        dotRadius = 3.2973f,
        dotCenters = listOf(
            Offset(22.8068f, 31.4591f),
            Offset(22.8068f, 48.6485f),
            Offset(14.2121f, 48.6485f),
            Offset(31.4015f, 5.4474f),
            Offset(14.2121f, 22.8634f),
            Offset(22.8068f, 5.4474f),
            Offset(31.4015f, 48.6485f),
            Offset(39.9963f, 22.8634f),
            Offset(31.4015f, 31.4591f),
            Offset(39.9963f, 48.6485f),
            Offset(48.591f, 57.2433f),
            Offset(57.1857f, 5.4474f),
            Offset(57.1857f, 22.8634f),
            Offset(74.3752f, 22.8634f),
            Offset(74.3752f, 14.0421f),
            Offset(74.3752f, 5.4474f),
            Offset(65.7804f, 5.4474f),
            Offset(14.2121f, 14.2696f),
            Offset(39.9963f, 14.2696f),
            Offset(57.1857f, 14.2696f),
            Offset(65.7804f, 22.8634f),
            Offset(65.7804f, 31.4591f),
            Offset(74.3752f, 48.6485f),
            Offset(48.591f, 65.838f),
            Offset(65.7804f, 48.6485f),
            Offset(5.6174f, 57.2433f),
            Offset(65.7804f, 57.2433f),
            Offset(5.6174f, 65.8946f),
            Offset(74.3752f, 65.8946f),
            Offset(65.7804f, 65.8946f),
            Offset(22.8068f, 74.4893f),
            Offset(31.4015f, 74.4893f),
            Offset(39.9963f, 74.4893f),
            Offset(48.591f, 74.4893f),
            Offset(14.2121f, 74.547f),
            Offset(5.6174f, 74.547f),
            Offset(65.7804f, 74.547f),
            Offset(65.7804f, 40.0538f)
        )
    )
}

@Preview(showBackground = true)
@Composable
private fun DottedPasskeyPreview() {
    Box(modifier = Modifier.padding(12.dp)) {
        Image(imageVector = NovaIcons.DottedPasskey, contentDescription = null)
    }
}
