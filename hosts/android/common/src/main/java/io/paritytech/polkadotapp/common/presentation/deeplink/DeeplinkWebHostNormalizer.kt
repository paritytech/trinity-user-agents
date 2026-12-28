package io.paritytech.polkadotapp.common.presentation.deeplink

import android.net.Uri
import io.paritytech.polkadotapp.common.presentation.deeplink.DeepLinkHandler.Companion.APP_SCHEME
import io.paritytech.polkadotapp.common.presentation.deeplink.DeepLinkHandler.Companion.WEB_HTTPS_SCHEME
import io.paritytech.polkadotapp.common.presentation.deeplink.DeepLinkHandler.Companion.WEB_HTTP_SCHEME
import uniffi.truapi.Stack

private fun webDeeplinkHostOrNull(scheme: String?, host: String?): String? =
    host?.takeIf { scheme == WEB_HTTPS_SCHEME || scheme == WEB_HTTP_SCHEME }

/**
 * Rewrites a web link to a product or an action to the app scheme. A product link opens the product under the id the
 * [stack] serves it by, whether it is a share link on the stack's gateway (`browse.paseo.li/a` and `paseo.li/app.dim2/a`
 * -> `polkadotapp://browse.paseo/a` and `polkadotapp://app.dim2.paseo/a`) or a direct dotNS link (`game.dot/a` ->
 * `polkadotapp://game.paseo/a`). Any other link on the gateway's bare host carries the action in the path
 * (`paseo.li/pair` -> `polkadotapp://pair`). A first segment with a dot names a product, never an action, so a product
 * link the stack refuses is not read as one. Null for any other link.
 */
internal fun Uri.toAppSchemeDeeplinkOrNull(stack: Stack): Uri? {
    productDeeplink(scheme, toString(), stack)?.let { return Uri.parse(it) }

    val segments = pathSegments.orEmpty()
    val action = bareHostDeeplinkAction(scheme, host, segments, stack) ?: return null
    val rest = segments.drop(1)
    return buildUpon()
        .scheme(APP_SCHEME)
        .authority(action)
        .path(if (rest.isEmpty()) "" else rest.joinToString(separator = "/", prefix = "/"))
        .build()
}

internal fun bareHostDeeplinkAction(
    scheme: String?,
    host: String?,
    pathSegments: List<String>,
    stack: Stack,
): String? {
    val webHost = webDeeplinkHostOrNull(scheme, host) ?: return null
    if (webHost != stack.productShareHost()) return null

    return pathSegments.firstOrNull()?.takeIf { '.' !in it }
}

internal fun productDeeplink(scheme: String?, url: String, stack: Stack): String? {
    if (scheme != WEB_HTTPS_SCHEME && scheme != WEB_HTTP_SCHEME) return null
    val link = stack.parseProductLink(url) ?: return null
    return "$APP_SCHEME://${link.identifier.value}${link.path}"
}
