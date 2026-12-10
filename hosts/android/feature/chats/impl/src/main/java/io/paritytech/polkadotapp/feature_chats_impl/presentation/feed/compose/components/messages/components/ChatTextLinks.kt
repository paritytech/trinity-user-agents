package io.paritytech.polkadotapp.feature_chats_impl.presentation.feed.compose.components.messages.components

internal data class ChatTextLink(
    val start: Int,
    val end: Int,
    val value: String,
    val isEmail: Boolean
)

/** Same expression as `android.util.Patterns.EMAIL_ADDRESS`, which JVM unit tests cannot load. */
private val EmailAddressRegex = Regex(
    "[a-zA-Z0-9+._%\\-]{1,256}@[a-zA-Z0-9][a-zA-Z0-9\\-]{0,64}(\\.[a-zA-Z0-9][a-zA-Z0-9\\-]{0,25})+"
)

/**
 * Finds the email addresses and the web URLs of [text]. Where two matches overlap, the one that starts first wins,
 * and of two that start at the same index the longer one wins, so `alice@example.com` is one email link.
 */
internal fun findChatTextLinks(text: String, webUrlRegex: Regex): List<ChatTextLink> {
    val emails = EmailAddressRegex.findAll(text).map { it.toChatTextLink(isEmail = true) }
    val webUrls = webUrlRegex.findAll(text).map { it.toChatTextLink(isEmail = false) }

    val candidates = (emails + webUrls).sortedWith(compareBy<ChatTextLink> { it.start }.thenByDescending { it.end })

    val links = mutableListOf<ChatTextLink>()
    for (candidate in candidates) {
        if (candidate.start >= (links.lastOrNull()?.end ?: 0)) links += candidate
    }
    return links
}

private fun MatchResult.toChatTextLink(isEmail: Boolean) = ChatTextLink(
    start = range.first,
    end = range.last + 1,
    value = value,
    isEmail = isEmail
)
