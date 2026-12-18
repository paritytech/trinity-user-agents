package io.paritytech.polkadotapp.design.theme.hue

import io.paritytech.polkadotapp.designsystem.colors.PolkadotColorsPalette
import java.nio.ByteBuffer
import java.nio.ByteOrder

private const val HUE_ROWS = 360
private const val RESOURCE = "hue-themes.bin"

/**
 * The table design/tools/generate-hue-themes.mjs writes: 360 day rows, 360 night rows, then the designed hue themes
 * by day. Every theme is built from its row once and kept, so a theme's palette is one instance.
 */
internal object HueThemeTable {
    private val rowCount = 2 * HUE_ROWS + DESIGNED_HUE_THEME_IDS.size

    private val values: IntArray by lazy {
        val bytes = HueThemeTable::class.java.getResourceAsStream(RESOURCE)?.use { it.readBytes() }
            ?: error("$RESOURCE is missing from the design module")
        val ints = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN).asIntBuffer()
        check(ints.remaining() == rowCount * HUE_THEME_TOKEN_COUNT) { "$RESOURCE does not match HueThemePalette" }
        IntArray(ints.remaining()).also(ints::get)
    }

    private val palettes = arrayOfNulls<PolkadotColorsPalette>(rowCount)

    fun hue(degrees: Int, night: Boolean): PolkadotColorsPalette = palette((if (night) HUE_ROWS else 0) + degrees)

    fun designed(id: String): PolkadotColorsPalette {
        val offset = DESIGNED_HUE_THEME_IDS.indexOf(id)
        require(offset >= 0) { "No designed hue theme $id" }
        return palette(2 * HUE_ROWS + offset)
    }

    @Synchronized
    private fun palette(row: Int): PolkadotColorsPalette = palettes[row] ?: HueThemePalette(
        values.copyOfRange(row * HUE_THEME_TOKEN_COUNT, (row + 1) * HUE_THEME_TOKEN_COUNT)
    ).also { palettes[row] = it }
}
