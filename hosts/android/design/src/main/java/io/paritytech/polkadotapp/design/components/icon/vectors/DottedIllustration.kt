package io.paritytech.polkadotapp.design.components.icon.vectors

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.PathBuilder
import androidx.compose.ui.graphics.vector.path
import androidx.compose.ui.unit.dp

private const val DOTTED_ILLUSTRATION_SIZE = 80f

internal fun dottedIllustration(name: String, dotRadius: Float, dotCenters: List<Offset>): ImageVector {
    return ImageVector.Builder(
        name = name,
        defaultWidth = DOTTED_ILLUSTRATION_SIZE.dp,
        defaultHeight = DOTTED_ILLUSTRATION_SIZE.dp,
        viewportWidth = DOTTED_ILLUSTRATION_SIZE,
        viewportHeight = DOTTED_ILLUSTRATION_SIZE
    ).apply {
        path(fill = SolidColor(Color(0xFF000000))) {
            dotCenters.forEach { addDot(center = it, radius = dotRadius) }
        }
    }.build()
}

private fun PathBuilder.addDot(center: Offset, radius: Float) {
    moveTo(center.x - radius, center.y)
    arcToRelative(radius, radius, 0f, isMoreThanHalf = true, isPositiveArc = true, dx1 = radius * 2, dy1 = 0f)
    arcToRelative(radius, radius, 0f, isMoreThanHalf = true, isPositiveArc = true, dx1 = -radius * 2, dy1 = 0f)
    close()
}
