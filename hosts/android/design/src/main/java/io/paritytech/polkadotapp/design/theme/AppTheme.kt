package io.paritytech.polkadotapp.design.theme

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.design.theme.hue.HueThemeTable
import io.paritytech.polkadotapp.designsystem.colors.PolkadotColorsPalette
import io.paritytech.polkadotapp.designsystem.themes.PolkadotAppTheme

private const val DAY_PREFIX = 'h'
private const val NIGHT_PREFIX = 'd'
private const val FULL_TURN = 360

/**
 * A theme the app can wear: Berlin, untinted, by day or by night; a designed hue theme; or any whole-degree hue by
 * day or by night. Every theme but Berlin is a row of the generated hue themes table.
 *
 * [id] is what the app stores: a designed theme's id, or `h<degrees>` by day and `d<degrees>` by night.
 */
@Immutable
sealed interface AppTheme {
    val id: String
    val isDark: Boolean

    fun colors(): PolkadotColorsPalette

    data class Berlin(val night: Boolean) : AppTheme {
        private val designed get() = if (night) PolkadotAppTheme.BerlinNight else PolkadotAppTheme.BerlinDay

        override val id: String get() = designed.id
        override val isDark: Boolean get() = night

        override fun colors(): PolkadotColorsPalette = if (night) nightPalette else dayPalette

        private companion object {
            val dayPalette by lazy { PolkadotAppTheme.BerlinDay.colors() }
            val nightPalette by lazy { PolkadotAppTheme.BerlinNight.colors() }
        }
    }

    /** A designed hue theme, generated from its own seed, whose hue it sits at on the theme line. They are light. */
    enum class Designed(private val designed: PolkadotAppTheme, val hue: Double) : AppTheme {
        Tokyo(PolkadotAppTheme.Tokyo, hue = 13.7),
        Lisbon(PolkadotAppTheme.Lisbon, hue = 49.63),
        Malta(PolkadotAppTheme.Malta, hue = 162.48);

        override val id: String get() = designed.id
        override val isDark: Boolean get() = false

        override fun colors(): PolkadotColorsPalette = HueThemeTable.designed(name.lowercase())
    }

    data class Hue(val degrees: Int, val night: Boolean) : AppTheme {
        init {
            require(degrees in 0 until FULL_TURN) { "A hue is a whole degree from 0 to 359, not $degrees" }
        }

        override val id: String get() = "${if (night) NIGHT_PREFIX else DAY_PREFIX}$degrees"
        override val isDark: Boolean get() = night

        override fun colors(): PolkadotColorsPalette = HueThemeTable.hue(degrees, night)

        companion object {
            fun wrapping(degrees: Int, night: Boolean) = Hue(((degrees % FULL_TURN) + FULL_TURN) % FULL_TURN, night)
        }
    }

    companion object {
        val DEFAULT: AppTheme = Berlin(night = true)

        fun fromId(id: String?): AppTheme = id?.let(::hueFromId) ?: when (PolkadotAppTheme.fromId(id)) {
            PolkadotAppTheme.BerlinNight -> Berlin(night = true)
            PolkadotAppTheme.BerlinDay -> Berlin(night = false)
            PolkadotAppTheme.Tokyo -> Designed.Tokyo
            PolkadotAppTheme.Lisbon -> Designed.Lisbon
            PolkadotAppTheme.Malta -> Designed.Malta
        }

        private fun hueFromId(id: String): Hue? {
            val night = when (id.firstOrNull()) {
                DAY_PREFIX -> false
                NIGHT_PREFIX -> true
                else -> return null
            }
            val digits = id.drop(1)
            val degrees = digits.toIntOrNull()?.takeIf { it in 0 until FULL_TURN && it.toString() == digits }
            return degrees?.let { Hue(it, night) }
        }
    }
}
