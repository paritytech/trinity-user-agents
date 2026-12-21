package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal

import kotlin.random.Random

internal object UsernameSuggestions {
    private val adjectives = listOf(
        "quiet", "lunar", "velvet", "cosmic", "amber", "brisk", "silver", "nimble", "solar", "misty", "bold", "clever",
        "gentle", "hidden", "polar", "rapid", "sunny", "witty", "coral", "crimson", "dusky", "golden", "hazy", "ivory",
        "jolly", "mellow", "neon", "olive", "plush", "rustic", "stellar", "tidal", "urban", "vivid", "wild", "zesty",
        "frosty", "noble", "swift", "calm"
    )

    private val nouns = listOf(
        "otter", "falcon", "fern", "comet", "maple", "lynx", "harbor", "pixel", "koala", "orbit", "cedar", "heron",
        "meadow", "nova", "panda", "quartz", "raven", "sparrow", "tiger", "willow", "yak", "badger", "canyon", "dune",
        "ember", "fjord", "gecko", "iris", "jaguar", "kiwi", "lotus", "marlin", "nebula", "owl", "pebble", "reef",
        "summit", "tulip", "walrus", "zephyr", "parrot", "bison"
    )

    private val generatedLength = 7..16
    private const val MAX_LENGTH = 20
    private const val ONE_LINE_LENGTH = 10
    private const val MAX_LINE_LENGTH = 13
    private const val MIN_SECOND_LINE = 3

    /**
     * Where a name too long for one line goes onto its second: after one of our adjectives when it starts with one,
     * else halfway.
     */
    fun lineBreak(name: String): Int? {
        if (name.length <= ONE_LINE_LENGTH) return null
        val adjective = adjectives
            .filter { name.startsWith(it) && name.length - it.length >= MIN_SECOND_LINE }
            .maxOfOrNull { it.length }
        return if (adjective != null && maxOf(adjective, name.length - adjective) <= MAX_LINE_LENGTH) {
            adjective
        } else {
            (name.length + 1) / 2
        }
    }

    fun name(): String = generateSequence { adjectives.random() + nouns.random() }
        .first { it.length in generatedLength }

    fun names(count: Int, excluding: String): List<String> = generateSequence { name() }
        .filter { it != excluding }
        .distinct()
        .take(count)
        .toList()

    fun digits(): Int = Random.nextInt(1, 100)

    /** Lower-case letters and digits only, as a username takes them. */
    fun clean(text: String): String = text.lowercase()
        .filter { it in 'a'..'z' || it in '0'..'9' }
        .take(MAX_LENGTH)
}
