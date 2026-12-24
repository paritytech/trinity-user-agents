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

val NovaIcons.DottedLock: ImageVector by lazy(LazyThreadSafetyMode.NONE) {
    dottedIllustration(
        name = "DottedLock",
        dotRadius = 3.2973f,
        dotCenters = listOf(
            Offset(22.8121f, 31.4581f),
            Offset(14.2173f, 48.6485f),
            Offset(31.4068f, 5.4474f),
            Offset(22.8121f, 22.8643f),
            Offset(40.0015f, 5.4474f),
            Offset(48.5963f, 5.4474f),
            Offset(40.0015f, 57.2433f),
            Offset(40.0015f, 65.838f),
            Offset(57.191f, 22.8643f),
            Offset(22.8121f, 14.2686f),
            Offset(57.191f, 14.2686f),
            Offset(57.191f, 31.4581f),
            Offset(65.7857f, 48.6485f),
            Offset(14.2173f, 57.2433f),
            Offset(65.7857f, 57.2433f),
            Offset(14.2173f, 65.8946f),
            Offset(65.7857f, 65.8946f),
            Offset(22.8121f, 74.4893f),
            Offset(31.4068f, 74.4893f),
            Offset(40.0015f, 74.4893f),
            Offset(48.5963f, 74.4893f),
            Offset(57.191f, 74.4893f),
            Offset(14.2173f, 74.546f),
            Offset(65.7857f, 74.546f),
            Offset(22.8121f, 40.0538f),
            Offset(14.2173f, 40.0538f),
            Offset(31.4068f, 40.0538f),
            Offset(40.0015f, 40.0538f),
            Offset(48.5963f, 40.0538f),
            Offset(57.191f, 40.0538f),
            Offset(65.7857f, 40.0538f)
        )
    )
}

@Preview(showBackground = true)
@Composable
private fun DottedLockPreview() {
    Box(modifier = Modifier.padding(12.dp)) {
        Image(imageVector = NovaIcons.DottedLock, contentDescription = null)
    }
}
