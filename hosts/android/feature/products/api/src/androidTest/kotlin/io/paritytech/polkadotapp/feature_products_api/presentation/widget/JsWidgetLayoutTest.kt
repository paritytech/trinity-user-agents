package io.paritytech.polkadotapp.feature_products_api.presentation.widget

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.net.Uri
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.unit.dp
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import coil.imageLoader
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.designsystem.themes.PolkadotAppTheme
import io.paritytech.polkadotapp.feature_products_api.model.JsAlignment
import io.paritytech.polkadotapp.feature_products_api.model.JsArrangement
import io.paritytech.polkadotapp.feature_products_api.model.JsColor
import io.paritytech.polkadotapp.feature_products_api.model.JsImageFit
import io.paritytech.polkadotapp.feature_products_api.model.JsImageSource
import io.paritytech.polkadotapp.feature_products_api.model.JsModifier
import io.paritytech.polkadotapp.feature_products_api.model.JsWidget
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import kotlin.math.abs

/** The layout rules of `renderer.rs`, which iOS draws the same way. */
@RunWith(AndroidJUnit4::class)
class JsWidgetLayoutTest {
    @get:Rule
    val compose = createComposeRule()

    @Test
    fun aSpacerWithNoSizeTakesWhatItsRowHasLeft() {
        draw(
            JsWidget.Row(
                modifiers = listOf(JsModifier.Size(width = 100)),
                children = listOf(block(JsColor.FG_ERROR), JsWidget.Spacer(), block(JsColor.FG_SUCCESS)),
            ),
        )

        assertEquals(80, boundsOf(success)?.left?.inDp())
    }

    @Test
    fun aSpacerKeepsItsMinimumWhenItsRowIsShortOfRoom() {
        draw(
            JsWidget.Row(
                modifiers = listOf(JsModifier.Size(width = 100)),
                children = listOf(
                    block(JsColor.FG_ERROR),
                    JsWidget.Spacer(modifiers = listOf(JsModifier.Size(minWidth = 30))),
                    JsWidget.Box(
                        modifiers = listOf(JsModifier.Background(JsColor.FG_SUCCESS)),
                        children = listOf(JsWidget.Text("enough words to want more room than the row has")),
                    ),
                ),
            ),
        )

        assertEquals(50, boundsOf(success)?.left?.inDp())
    }

    @Test
    fun aRowWithOnlyAMinimumWidthKeepsItsChildrenAtTheStart() {
        draw(
            JsWidget.Row(
                modifiers = listOf(JsModifier.Size(minWidth = 100)),
                horizontalArrangement = JsArrangement.END,
                children = listOf(block(JsColor.FG_SUCCESS)),
            ),
        )

        assertEquals(0, boundsOf(success)?.left?.inDp())
    }

    @Test
    fun aChildFillingTheHeightOfARowWithNoHeightIsAsTallAsTheTallestChild() {
        draw(
            JsWidget.Row(
                children = listOf(
                    block(JsColor.FG_ERROR),
                    JsWidget.Box(
                        modifiers = listOf(
                            JsModifier.Size(width = 20),
                            JsModifier.FillMaxHeight(),
                            JsModifier.Background(JsColor.FG_SUCCESS),
                        ),
                    ),
                ),
            ),
        )

        assertEquals(20, boundsOf(success)?.height()?.inDp())
    }

    @Test
    fun aPictureWithNoSizeOfItsOwnTakesOneDpPerPixel() {
        val image = JsWidget.Image(source = JsImageSource.Archive("small.png"), fit = JsImageFit.CONTAIN)

        val drawn = drawPicture(30, 20, image)

        assertEquals(listOf(30, 20), listOf(drawn.width().inDp(), drawn.height().inDp()))
    }

    @Test
    fun aLargePictureWithNoSizeOfItsOwnIsShrunkToFit() {
        val image = JsWidget.Image(source = JsImageSource.Archive("large.png"), fit = JsImageFit.FILL)

        val drawn = drawPicture(600, 300, image)

        assertEquals(listOf(100, 50), listOf(drawn.width().inDp(), drawn.height().inDp()))
    }

    @Test
    fun aPictureSizedOnOneSideTakesTheOtherFromItsProportions() {
        val image = JsWidget.Image(
            source = JsImageSource.Archive("wide.png"),
            fit = JsImageFit.COVER,
            modifiers = listOf(JsModifier.Size(width = 40)),
        )

        val drawn = drawPicture(80, 40, image)

        assertEquals(listOf(40, 20), listOf(drawn.width().inDp(), drawn.height().inDp()))
    }

    /** A product can send any size of picture, and one is never drawn larger than the screen. */
    @Test
    fun aPictureLargerThanTheScreenIsDecodedNoLargerThanTheScreen() {
        val metrics = context.resources.displayMetrics
        val screen = maxOf(metrics.widthPixels, metrics.heightPixels)
        val image = JsWidget.Image(source = JsImageSource.Archive("huge.png"), fit = JsImageFit.CONTAIN)

        drawPicture(screen * 2, screen / 2, image)

        val memory = checkNotNull(context.imageLoader.memoryCache)
        val decodedWidths = memory.keys.mapNotNull { memory[it]?.bitmap?.width }
        assertTrue("decoded $decodedWidths for a screen of $screen", decodedWidths.isNotEmpty() && decodedWidths.all { it <= screen })
    }

    /** iOS keeps a picture's scale and lets its card cut it off, rather than shrinking it to fit. */
    @Test
    fun aPictureWiderThanItsSpaceAlignedAtTheStartShowsItsStart() {
        assertEquals(listOf(pureRed), thirdsShownOfAWidePicture(JsAlignment.TOP_START))
    }

    @Test
    fun aPictureWiderThanItsSpaceAlignedAtTheCenterShowsItsMiddle() {
        assertEquals(listOf(pureBlue), thirdsShownOfAWidePicture(JsAlignment.TOP_CENTER))
    }

    @Test
    fun aPictureWiderThanItsSpaceAlignedAtTheEndShowsItsEnd() {
        assertEquals(listOf(pureGreen), thirdsShownOfAWidePicture(JsAlignment.TOP_END))
    }

    /** A side with no size of its own is still limited by the parent, as on iOS, so the whole picture shows. */
    @Test
    fun aWidePictureSizedOnlyInHeightIsShrunkToItsSpace() {
        val image = JsWidget.Image(
            source = JsImageSource.Archive("wide.png"),
            fit = JsImageFit.CONTAIN,
            modifiers = listOf(JsModifier.Size(height = 20)),
        )

        val drawn = drawPicture(200, 20, image)

        assertEquals(listOf(100, 10), listOf(drawn.width().inDp(), drawn.height().inDp()))
    }

    /** A `Materials` node is as large as its children, so its own parent decides which side of them shows. */
    @Test
    fun aPictureInsideMaterialsRunsPastTheSideTheMaterialsParentDoesNotAlignItTo() {
        assertEquals(listOf(pureGreen), thirdsShownOfAWidePicture(JsAlignment.BOTTOM_END, inMaterials = true))
    }

    /**
     * Draws a picture three times as wide as the space, in red, blue and green thirds, in a box that
     * aligns it at `alignment`, and returns the thirds that show.
     */
    private fun thirdsShownOfAWidePicture(alignment: JsAlignment, inMaterials: Boolean = false): List<Color> {
        val thirds = listOf(pureRed, pureBlue, pureGreen)
        val file = pictureFile(300, 20, thirds.map { it.toArgb() })
        val picture = JsWidget.Image(
            source = JsImageSource.Archive("thirds.png"),
            fit = JsImageFit.FILL,
            modifiers = listOf(JsModifier.Size(width = 300, height = 20)),
        )
        val child = if (inMaterials) JsWidget.Materials(node = 0, children = listOf(picture)) else picture
        draw(JsWidget.Box(contentAlignment = alignment, children = listOf(child)), images = JsImageResolver { Uri.fromFile(file) })
        compose.waitUntil(timeoutMillis = 5_000) { thirds.any { boundsOf(it) != null } }

        return thirds.filter { boundsOf(it) != null }
    }

    /**
     * Draws `image` showing a red picture of this many pixels, read from a PNG file as a product's
     * images are, and returns where it landed.
     */
    private fun drawPicture(width: Int, height: Int, image: JsWidget.Image): android.graphics.Rect {
        val file = pictureFile(width, height)
        draw(image, images = JsImageResolver { Uri.fromFile(file) })
        compose.waitUntil(timeoutMillis = 5_000) { boundsOf(pureRed) != null }

        return checkNotNull(boundsOf(pureRed))
    }

    /** A PNG of this many pixels, in equal stripes of `colours` from left to right. */
    private fun pictureFile(width: Int, height: Int, colours: List<Int> = listOf(pureRed.toArgb())): File {
        val picture = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(picture)
        val stripe = width / colours.size.toFloat()
        colours.forEachIndexed { index, colour ->
            canvas.drawRect(stripe * index, 0f, stripe * (index + 1), height.toFloat(), Paint().apply { color = colour })
        }
        val file = File(context.cacheDir, "${width}x$height-${colours.joinToString("-")}.png")
        file.outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return file
    }

    private fun draw(widget: JsWidget, images: JsImageResolver = JsImageResolver { null }) {
        compose.setContent {
            PolkadotTheme(theme = PolkadotAppTheme.BerlinNight) {
                CompositionLocalProvider(LocalJsImageResolver provides images) {
                    Box(Modifier.size(100.dp).background(Color.Black)) {
                        JsWidgetRenderer(widget = widget, jsEventHandler = { _, _ -> })
                    }
                }
            }
        }
    }

    /** Where the pixels of `colour` lie, in pixels, or null if none were drawn. */
    private fun boundsOf(colour: Color): android.graphics.Rect? {
        val pixels = compose.onRoot().captureToImage().toPixelMap()
        var found: android.graphics.Rect? = null
        for (y in 0 until pixels.height) {
            for (x in 0 until pixels.width) {
                if (pixels[x, y].isCloseTo(colour)) {
                    found = (found ?: android.graphics.Rect(x, y, x, y)).apply { union(x, y) }
                }
            }
        }
        return found?.apply { right += 1; bottom += 1 }
    }

    private val context get() = InstrumentationRegistry.getInstrumentation().targetContext

    private fun Int.inDp(): Int = Math.round(this / compose.density.density)

    private fun Color.isCloseTo(other: Color) =
        abs(red - other.red) < 0.05f && abs(green - other.green) < 0.05f && abs(blue - other.blue) < 0.05f

    private fun block(color: JsColor) = JsWidget.Box(
        modifiers = listOf(JsModifier.Size(width = 20, height = 20), JsModifier.Background(color)),
    )

    private val success = Color(red = 34, green = 197, blue = 94)
    private val pureRed = Color(red = 255, green = 0, blue = 0)
    private val pureBlue = Color(red = 0, green = 0, blue = 255)
    private val pureGreen = Color(red = 0, green = 255, blue = 0)
}
