package io.paritytech.polkadotapp.feature_products_impl.domain.pocket

import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.feature_products_api.domain.pocket.PocketCard
import io.paritytech.polkadotapp.feature_products_api.domain.pocket.PocketCardKey
import io.paritytech.polkadotapp.feature_products_api.model.PrivilegedProducts
import uniffi.truapi.ProductId
import uniffi.truapi.RendererNode
import uniffi.truapi.Stack
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject
import javax.inject.Singleton

/** The cards the core pins: present on first run, removable by nobody. */
interface PinnedPocketCards {
    /** The host-placed card [key] names, if it names one. */
    fun pinned(key: PocketCardKey): CachedPocketCard?

    /** Whether the app ships the image at [path] for the product behind a pinned card, so it needs no archive. */
    fun bundlesImage(productId: ProductId, path: String): Boolean
}

/**
 * The cards the core pins, each drawn from a face bundled with the app until its product streams
 * its own.
 *
 * Keep in step with Humanity: `assets/pocket/` is an exact copy of `blueprint.json` (here
 * `humanity.json`) and the `blueprint-*` images in `apps/humanity-worker/public/pocket/` of
 * paritytech/individuality-apps, the face its worker draws until the card is ready, so the card does
 * not change when the worker takes over. Copy them again when they change there, into the iOS app's
 * `Pocket/Faces` too.
 *
 * The wordmark scales with the card, so it moves a little when the real card appears. Humanity can draw
 * it at its real size, and this copy with it, once Android cuts off an image wider than its card:
 * https://github.com/paritytech/trinity-user-agents/issues/2827
 */
@Singleton
class AssetPinnedPocketCards @Inject constructor(
    @param:ApplicationContext private val context: Context,
    private val stack: Stack?,
) : PinnedPocketCards {
    private val bundledFaces = ConcurrentHashMap<String, RendererNode>()
    private val bundledImages by lazy { context.assets.list("pocket").orEmpty().map { "pocket/$it" }.toSet() }

    override fun pinned(key: PocketCardKey): CachedPocketCard? {
        val card = pinnedOn(key.productId).firstOrNull { it.cardId == key.cardId.value } ?: return null

        return CachedPocketCard(
            card = PocketCard(key, card.title, privileged = true),
            face = bundledFace(card.cardId),
        )
    }

    override fun bundlesImage(productId: ProductId, path: String): Boolean =
        pinnedOn(productId).isNotEmpty() && path in bundledImages

    private fun pinnedOn(productId: ProductId): List<PrivilegedProducts.Card> =
        PrivilegedProducts.pinnedCards(stack).filter { it.productId == productId }

    // Bundled with the app, so a failure here is a build defect rather than product input.
    private fun bundledFace(cardId: String): RendererNode = bundledFaces.getOrPut(cardId) {
        readPocketFace(context.assets.open("pocket/$cardId.json").bufferedReader().readText())
            .getOrElse { throw IllegalStateException("bundled Pocket face '$cardId' is invalid", it) }
    }
}
