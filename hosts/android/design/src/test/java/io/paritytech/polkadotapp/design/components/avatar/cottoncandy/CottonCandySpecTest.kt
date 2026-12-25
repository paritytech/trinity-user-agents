package io.paritytech.polkadotapp.design.components.avatar.cottoncandy

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

// The vectors come from the reference implementation in docs/design/cotton-candy-avatar; every field must match.
class CottonCandySpecTest {
    private val vectors = javaClass.classLoader!!.getResource("cotton-candy-vectors.txt")!!.readText()
        .lines()
        .filter { it.isNotBlank() && !it.startsWith("#") }

    @Test
    fun `every vector gives the reference avatar`() {
        assertTrue(vectors.size >= 1000)
        val failures = vectors.mapNotNull { line ->
            val input = line.substringBefore(" ")
            val got = describe(if (input == "-") ByteArray(0) else input.chunked(2).map { it.toInt(16).toByte() }.toByteArray())
            if (got == line) null else "want $line\ngot  $got"
        }
        assertEquals(failures.take(5).joinToString("\n"), 0, failures.size)
    }

    @Test
    fun `an account seeds from its 32 bytes`() {
        val alice = "d43593c715fdd31c61141abd04a99fd6822c8558854ccde39a5684e7a56da27d".chunked(2).map { it.toInt(16).toByte() }.toByteArray()

        assertEquals(1751689595L, CottonCandySpec.seedOf(alice).toLong() and 0xFFFFFFFFL)
    }

    private fun describe(bytes: ByteArray): String {
        val seed = CottonCandySpec.seedOf(bytes)
        val random = Mulberry32(seed)
        val draws = List(3) { (random.next() * 4294967296.0).toLong() }
        val spec = CottonCandySpec.from(seed)
        val colours = listOf(spec.one, spec.two, spec.pale1, spec.pale2, spec.edge, spec.ink, spec.inkShadow).map { "#%06x".format(it and 0xFFFFFF) }
        val fields = listOf(
            if (bytes.isEmpty()) "-" else bytes.joinToString("") { "%02x".format(it) },
            (seed.toLong() and 0xFFFFFFFFL).toString(),
        ) + draws.map { it.toString() } + listOf(
            spec.family.name.lowercase(),
            spec.split.name.lowercase(),
            spec.cloudTone,
            spec.groundTone,
            if (spec.lighter) "1" else "0",
        ) + spec.hues.map { it.toString() } + colours + spec.axis.map { it.toString() } +
            spec.clouds.flatMap { listOf(it.x, it.y, it.rx, it.ry, it.rotation) }.map { it.toString() }
        return fields.joinToString(" ")
    }
}
