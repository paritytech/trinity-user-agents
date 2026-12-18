package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal.compose

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.unit.dp

private const val PIP_LENGTH = 0.01167f

/** Two dice, the front one square on and the back one tipped over it, drawn on a 28-point grid as in the frames. */
internal val RerollIcon: ImageVector by lazy(LazyThreadSafetyMode.NONE) {
    ImageVector.Builder(
        name = "Reroll",
        defaultWidth = 28.dp,
        defaultHeight = 28.dp,
        viewportWidth = 28f,
        viewportHeight = 28f
    ).apply {
        path(
            stroke = SolidColor(Color.Black),
            strokeLineWidth = 2f,
            strokeLineCap = StrokeCap.Round,
            strokeLineJoin = StrokeJoin.Round
        ) {
            moveTo(20.9067f, 16.3334f)
            lineTo(24.99f, 12.2501f)
            curveTo(25.4229f, 11.77f, 25.6625f, 11.1465f, 25.6625f, 10.5001f)
            curveTo(25.6625f, 9.85364f, 25.4229f, 9.23015f, 24.99f, 8.75006f)
            lineTo(19.1567f, 3.01006f)
            curveTo(18.6766f, 2.57719f, 18.0531f, 2.33761f, 17.4067f, 2.33761f)
            curveTo(16.7602f, 2.33761f, 16.1368f, 2.57719f, 15.6567f, 3.01006f)
            lineTo(11.6667f, 7.00006f)

            listOf(7f to 21f, 11.6667f to 16.3333f, 17.5f to 7f, 21f to 10.5f).forEach { (x, y) ->
                moveTo(x, y)
                lineTo(x + PIP_LENGTH, y)
            }

            moveTo(4.66667f, 11.6667f)
            lineTo(14f, 11.6667f)
            curveTo(15.2887f, 11.6667f, 16.3333f, 12.7113f, 16.3333f, 14f)
            lineTo(16.3333f, 23.3333f)
            curveTo(16.3333f, 24.622f, 15.2887f, 25.6667f, 14f, 25.6667f)
            lineTo(4.66667f, 25.6667f)
            curveTo(3.378f, 25.6667f, 2.33333f, 24.622f, 2.33333f, 23.3333f)
            lineTo(2.33333f, 14f)
            curveTo(2.33333f, 12.7113f, 3.378f, 11.6667f, 4.66667f, 11.6667f)
            close()
        }
    }.build()
}
