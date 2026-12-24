package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.components.icons

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.unit.dp

val PhoneOutline: ImageVector by lazy(LazyThreadSafetyMode.NONE) {
    ImageVector.Builder(
        name = "PhoneOutline",
        defaultWidth = 56.dp,
        defaultHeight = 100.dp,
        viewportWidth = 56f,
        viewportHeight = 100f
    ).apply {
        path(stroke = SolidColor(Color.Black), strokeLineWidth = 3f) {
            moveTo(14f, 1.5f)
            lineTo(42f, 1.5f)
            arcTo(12.5f, 12.5f, 0f, isMoreThanHalf = false, isPositiveArc = true, 54.5f, 14f)
            lineTo(54.5f, 86f)
            arcTo(12.5f, 12.5f, 0f, isMoreThanHalf = false, isPositiveArc = true, 42f, 98.5f)
            lineTo(14f, 98.5f)
            arcTo(12.5f, 12.5f, 0f, isMoreThanHalf = false, isPositiveArc = true, 1.5f, 86f)
            lineTo(1.5f, 14f)
            arcTo(12.5f, 12.5f, 0f, isMoreThanHalf = false, isPositiveArc = true, 14f, 1.5f)
            close()
        }
        path(fill = SolidColor(Color.Black)) {
            moveTo(21.5f, 9f)
            lineTo(34.5f, 9f)
            arcTo(2.5f, 2.5f, 0f, isMoreThanHalf = false, isPositiveArc = true, 34.5f, 14f)
            lineTo(21.5f, 14f)
            arcTo(2.5f, 2.5f, 0f, isMoreThanHalf = false, isPositiveArc = true, 21.5f, 9f)
            close()
        }
    }.build()
}
