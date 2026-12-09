package io.paritytech.polkadotapp.design.components.avatar.cottoncandy

/**
 * Everything a Cotton Candy avatar is drawn from, computed from a 32-bit seed.
 *
 * A port of `avatarSpec` in `docs/design/cotton-candy-avatar/cotton-candy-avatar.mjs`, step for step: the order of
 * random draws and of every floating-point operation is the same, and [StrictMath] gives the same sines, cosines and
 * powers as the reference.
 * `CottonCandySpecTest` checks it against the expected output for 1212 inputs.
 *
 * Colours are ARGB ints; geometry is in whole units of a 1024 square.
 */
data class CottonCandySpec(
    val seed: Int,
    val family: Family,
    val split: Split,
    val cloudTone: String,
    val groundTone: String,
    val lighter: Boolean,
    val hues: List<Int>,
    val one: Int,
    val two: Int,
    val pale1: Int,
    val pale2: Int,
    val edge: Int,
    val ink: Int,
    val inkShadow: Int,
    /** The base gradient runs from (axis[0], axis[1]) to (axis[2], axis[3]). */
    val axis: List<Int>,
    val clouds: List<Cloud>,
) {
    enum class Family { BRIGHT, MUTED, SUNNY }

    /** How the disc is shared: equally, or with the main or the second colour taking more of it. */
    enum class Split { EVEN, MAIN, SECOND }

    data class Cloud(val x: Int, val y: Int, val rx: Int, val ry: Int, val rotation: Int)

    companion object {
        const val VERSION = 1

        /** FNV-1a over bytes: the 32-byte account ID for people, the UTF-8 of any other identifier. */
        fun seedOf(bytes: ByteArray): Int {
            var h = 0x811C9DC5.toInt()
            for (b in bytes) h = (h xor (b.toInt() and 0xFF)) * 16777619
            return h
        }

        fun seedOf(text: String): Int = seedOf(text.encodeToByteArray())

        fun from(bytes: ByteArray): CottonCandySpec = from(seedOf(bytes))

        fun from(seed: Int): CottonCandySpec {
            val r = Mulberry32(seed)
            val h1 = r.next() * 360
            val dv = r.next()
            val drift = (if (dv < 0.5) -1.0 else 1.0) * (22 + (if (dv < 0.5) dv else dv - 0.5) * 2 * 14)
            val lighter = r.next() < 0.5
            var k = r.next()
            var split = Split.SECOND
            for ((name, w) in SPLITS) {
                if (k < w) {
                    split = name
                    break
                }
                k -= w
            }
            val cv = r.next()
            val cloudTone = if (cv < 0.25) "dark" else if (cv < 0.55) "deep" else "vivid"
            val bv = r.next()
            val groundTone = if (bv < 0.3) "tinted" else if (bv < 0.48) "rich" else "pale"
            val family = if (sunnyHue(h1)) {
                r.next()
                Family.SUNNY
            } else if (r.next() < 0.2) Family.MUTED else Family.BRIGHT
            val table = FAMILIES.getValue(family)
            val second = if (family != Family.SUNNY && sunnyHue(h1 + drift)) -drift else drift
            val h2 = wrap(h1 + second)
            fun col(l0: Double, c: Double, h: Double): Int {
                var l = l0
                if (family == Family.BRIGHT && h > 20 && h < 55) l += (h - 20) / 35 * maxOf(0.0, 0.65 - l) * 0.9
                if (family != Family.SUNNY && h > 130 && h < 210) l -= 0.05 * StrictMath.sin((h - 130) / 80 * Math.PI)
                if (family == Family.SUNNY && StrictMath.abs(h - 100) < 30) l = minOf(0.95, l + 0.1 * StrictMath.cos((h - 100) * Math.PI / 60))
                return lchRgb(l, c, h)
            }
            val (hotL, hotC) = table.cloud.getValue(cloudTone)
            val (paleL, paleC) = table.ground.getValue(groundTone)
            val (step, ceil, floor) = table.second
            val l2 = if (lighter) minOf(hotL + step, ceil) else maxOf(hotL - step, floor)

            val q = Mulberry32(seed xor 0x5BD1E995)
            val a = q.next() * 2 * Math.PI
            val ux = StrictMath.cos(a)
            val uy = StrictMath.sin(a)
            val r1: Double
            val r2: Double
            when (split) {
                Split.EVEN -> { r1 = 330 + q.next() * 40; r2 = 330 + q.next() * 40 }
                Split.MAIN -> { r1 = 390 + q.next() * 40; r2 = 280 + q.next() * 30 }
                Split.SECOND -> { r1 = 280 + q.next() * 30; r2 = 390 + q.next() * 40 }
            }
            val seam = (r1 - r2) * 0.35
            val c1 = seam - r1 + 110
            val c2 = seam + r2 - 110
            val s1 = (q.next() - 0.5) * 120
            val s2 = (q.next() - 0.5) * 120
            val rot = round(a * 180 / Math.PI)
            val x1 = 512 + ux * c1 - uy * s1
            val y1 = 512 + uy * c1 + ux * s1
            val x2 = 512 + ux * c2 - uy * s2
            val y2 = 512 + uy * c2 + ux * s2
            val ry1 = round(r1 * (1 + q.next() * 0.3))
            val ry2 = round(r2 * (1 + q.next() * 0.3))
            return CottonCandySpec(
                seed = seed,
                family = family,
                split = split,
                cloudTone = cloudTone,
                groundTone = groundTone,
                lighter = lighter,
                hues = listOf(round(h1), round(h2)),
                one = col(hotL, hotC, h1),
                two = col(l2, hotC, h2),
                pale1 = lchRgb(paleL, paleC, h1),
                pale2 = lchRgb(paleL, paleC, h2),
                edge = lchRgb(0.98, 0.035, wrap(h1 + second / 2)),
                ink = if (family == Family.SUNNY) lchRgb(0.31, 0.07, h1) else WHITE,
                inkShadow = if (family == Family.SUNNY) lchRgb(paleL, paleC, h1) else WHITE,
                axis = listOf(round(512 - ux * 512), round(512 - uy * 512), round(512 + ux * 512), round(512 + uy * 512)),
                clouds = listOf(
                    Cloud(round(x1), round(y1), round(r1), ry1, rot),
                    Cloud(round(x2), round(y2), round(r2), ry2, rot),
                ),
            )
        }

        /** OKLCH to sRGB as an opaque ARGB int; chroma is lowered in steps of 0.005 until the colour fits. */
        internal fun lchRgb(l: Double, chroma: Double, h: Double): Int {
            val ang = h * Math.PI / 180
            val cosA = StrictMath.cos(ang)
            val sinA = StrictMath.sin(ang)
            var c = chroma
            while (c >= 0) {
                val a = c * cosA
                val b = c * sinA
                val l1 = l + 0.3963377774 * a + 0.2158037573 * b
                val m1 = l - 0.1055613458 * a - 0.0638541728 * b
                val s1 = l - 0.0894841775 * a - 1.291485548 * b
                val ll = l1 * l1 * l1
                val mm = m1 * m1 * m1
                val ss = s1 * s1 * s1
                val rgb = doubleArrayOf(
                    4.0767416621 * ll - 3.3077115913 * mm + 0.2309699292 * ss,
                    -1.2684380046 * ll + 2.6097574011 * mm - 0.3413193965 * ss,
                    -0.0041960863 * ll - 0.7034186147 * mm + 1.707614701 * ss,
                )
                if (rgb.all { it >= -0.0005 && it <= 1.0005 }) {
                    var argb = 0xFF
                    for (v in rgb) {
                        val x = minOf(1.0, maxOf(0.0, v))
                        argb = (argb shl 8) or round((if (x <= 0.0031308) 12.92 * x else 1.055 * StrictMath.pow(x, 1 / 2.4) - 0.055) * 255)
                    }
                    return argb
                }
                c -= 0.005
            }
            return 0xFF808080.toInt()
        }

        internal fun round(v: Double): Int = StrictMath.floor(v + 0.5).toInt()

        private fun wrap(h: Double): Double = ((h % 360) + 360) % 360

        private fun sunnyHue(h: Double): Boolean = wrap(h).let { it > 55 && it < 135 }

        private const val WHITE = -1

        private val SPLITS = listOf(Split.EVEN to 0.4, Split.MAIN to 0.3, Split.SECOND to 0.3)

        private class FamilyTable(
            val cloud: Map<String, Pair<Double, Double>>,
            val ground: Map<String, Pair<Double, Double>>,
            val second: Triple<Double, Double, Double>,
        )

        private val FAMILIES = mapOf(
            Family.BRIGHT to FamilyTable(
                cloud = mapOf("dark" to (0.45 to 0.18), "deep" to (0.52 to 0.2), "vivid" to (0.61 to 0.23)),
                ground = mapOf("pale" to (0.94 to 0.035), "tinted" to (0.87 to 0.08), "rich" to (0.8 to 0.11)),
                second = Triple(0.06, 0.67, 0.4),
            ),
            Family.MUTED to FamilyTable(
                cloud = mapOf("dark" to (0.42 to 0.07), "deep" to (0.48 to 0.08), "vivid" to (0.55 to 0.09)),
                ground = mapOf("pale" to (0.93 to 0.02), "tinted" to (0.86 to 0.04), "rich" to (0.78 to 0.055)),
                second = Triple(0.06, 0.62, 0.36),
            ),
            Family.SUNNY to FamilyTable(
                cloud = mapOf("dark" to (0.78 to 0.16), "deep" to (0.83 to 0.17), "vivid" to (0.88 to 0.18)),
                ground = mapOf("pale" to (0.97 to 0.03), "tinted" to (0.94 to 0.06), "rich" to (0.9 to 0.09)),
                second = Triple(0.05, 0.94, 0.74),
            ),
        )
    }
}

/** mulberry32: numbers in [0, 1) from a 32-bit seed. */
internal class Mulberry32(private var state: Int) {
    fun next(): Double {
        state += 0x6D2B79F5
        var t = (state xor (state ushr 15)) * (1 or state)
        t = (t + ((t xor (t ushr 7)) * (61 or t))) xor t
        return ((t xor (t ushr 14)).toLong() and 0xFFFFFFFFL).toDouble() / 4294967296.0
    }
}

/** How a spec is drawn, the same on every platform. Everything is in a 1024 square, clipped to the circle. */
object CottonCandyRecipe {
    /** A linear gradient along the axis: pale1 at the first offset, pale2 at the second. */
    val base = 0.25f to 0.75f

    /** Each cloud is an elliptical radial gradient of its colour reaching this many times its radii. */
    const val CLOUD_REACH = 5f / 3f

    /** (offset, alpha) stops of a cloud: falls off like a Gaussian blur, half at the radius itself. */
    val cloud = listOf(0f to 1f, 0.3f to 0.966f, 0.45f to 0.81f, 0.6f to 0.49f, 0.7f to 0.25f, 0.8f to 0.1f, 0.9f to 0.03f, 1f to 0f)

    /** (offset, alpha) stops of the edge glow, a radial gradient of the edge colour over the whole disc. */
    val edge = listOf(0.5f to 0f, 0.74f to 0.16f, 0.9f to 0.42f, 1f to 0.72f)

    /** The letter's shadow: a copy in inkShadow at this opacity, Gaussian-blurred with this standard deviation. */
    const val LETTER_SHADOW_OPACITY = 0.55f
    const val LETTER_SHADOW_SIGMA = 16f
}
