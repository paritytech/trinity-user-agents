package io.paritytech.polkadotapp.feature_connection_status_api.presentation.statusButton

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.unit.dp

internal object StatusGlyphs {
    val Slow: ImageVector by lazy(LazyThreadSafetyMode.NONE) {
        glyphBuilder(name = "StatusSlow").apply {
            path(stroke = SolidColor(Color.White), strokeLineWidth = 2f, strokeLineCap = StrokeCap.Round) {
                moveTo(6f, 1f)
                lineTo(6f, 7.2f)
            }
            path(fill = SolidColor(Color.White)) {
                moveTo(5f, 11f)
                arcTo(1f, 1f, 0f, isMoreThanHalf = true, isPositiveArc = true, x1 = 7f, y1 = 11f)
                arcTo(1f, 1f, 0f, isMoreThanHalf = true, isPositiveArc = true, x1 = 5f, y1 = 11f)
                close()
            }
        }.build()
    }

    val Offline: ImageVector by lazy(LazyThreadSafetyMode.NONE) {
        glyphBuilder(name = "StatusOffline").apply {
            path(stroke = SolidColor(Color.White), strokeLineWidth = 2f, strokeLineCap = StrokeCap.Round) {
                moveTo(1f, 1f)
                lineTo(11f, 11f)
                moveTo(11f, 1f)
                lineTo(1f, 11f)
            }
        }.build()
    }

    private fun glyphBuilder(name: String) = ImageVector.Builder(
        name = name,
        defaultWidth = 12.dp,
        defaultHeight = 12.dp,
        viewportWidth = 12f,
        viewportHeight = 12f,
    )
}
