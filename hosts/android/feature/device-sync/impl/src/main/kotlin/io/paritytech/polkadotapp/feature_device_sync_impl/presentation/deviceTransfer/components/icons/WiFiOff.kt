package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.icons

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.unit.dp

val WiFiOff: ImageVector by lazy(LazyThreadSafetyMode.NONE) {
    ImageVector.Builder(
        name = "WiFiOff",
        defaultWidth = 56.dp,
        defaultHeight = 56.dp,
        viewportWidth = 56f,
        viewportHeight = 56f
    ).apply {
        path(
            stroke = SolidColor(Color.Black),
            strokeLineWidth = 5.2f,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round
        ) {
            moveTo(28f, 46.67f)
            horizontalLineTo(28.02f)
            moveTo(19.83f, 38.33f)
            curveTo(22.01f, 36.2f, 24.95f, 35f, 28f, 35f)
            curveTo(31.05f, 35f, 33.99f, 36.2f, 36.17f, 38.33f)
            moveTo(11.67f, 30f)
            curveTo(14.98f, 26.76f, 19.17f, 24.58f, 23.73f, 23.73f)
            moveTo(44.33f, 30f)
            curveTo(42.93f, 28.63f, 41.36f, 27.43f, 39.65f, 26.45f)
            moveTo(4.67f, 20.58f)
            curveTo(7.55f, 18f, 10.85f, 15.92f, 14.41f, 14.41f)
            moveTo(51.33f, 20.58f)
            curveTo(47.77f, 17.4f, 43.6f, 14.98f, 39.07f, 13.47f)
            curveTo(34.54f, 11.95f, 29.75f, 11.39f, 24.99f, 11.8f)
            moveTo(4.67f, 4.67f)
            lineTo(51.33f, 51.33f)
        }
    }.build()
}
