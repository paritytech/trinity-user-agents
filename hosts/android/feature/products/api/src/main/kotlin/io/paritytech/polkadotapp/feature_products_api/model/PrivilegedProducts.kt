package io.paritytech.polkadotapp.feature_products_api.model

import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import uniffi.truapi.ExecutableKind
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId
import uniffi.truapi.privilegedProducts

/** The products the core names as part of the host, read by what the host uses each for. */
object PrivilegedProducts {
    data class Chat(val productId: ProductId, val roomId: String, val name: String)

    data class Card(val productId: ProductId, val cardId: String, val title: String)

    data class RefreshTarget(val productId: ProductId, val kinds: Set<ExecutableKind>)

    /** The chats the host places, listed on first run and left by nobody. */
    fun chats(tld: DotNsTld): List<Chat> = privilegedProducts(tld.value).flatMap { entry ->
        entry.usages.filterIsInstance<PrivilegedProductUsage.Chat>()
            .map { Chat(entry.productId, it.chat.roomId, it.chat.name) }
    }

    /** The cards the host pins in the Pocket, removable by nobody. */
    fun pinnedCards(tld: DotNsTld): List<Card> = privilegedProducts(tld.value).flatMap { entry ->
        entry.usages.filterIsInstance<PrivilegedProductUsage.Pocket>()
            .map { Card(entry.productId, it.card.cardId, it.card.title) }
    }

    /** The product that fills the Collectibles slot, if the network has one. */
    fun collectibles(tld: DotNsTld): ProductId? = privilegedProducts(tld.value)
        .firstOrNull { entry -> PrivilegedProductUsage.Collectibles in entry.usages }
        ?.productId

    /** The game, whose chat the host places. */
    fun game(tld: DotNsTld): ProductId = chats(tld).first().productId

    /** Every privileged product with the archives to download before anything opens it. */
    fun refreshTargets(tld: DotNsTld): List<RefreshTarget> = privilegedProducts(tld.value).map { entry ->
        RefreshTarget(entry.productId, executableKinds(entry.usages))
    }

    /** The app archive is kept for every privileged product; a chat and a card run in the worker, and an opened card is a widget page. */
    fun executableKinds(usages: List<PrivilegedProductUsage>): Set<ExecutableKind> =
        usages.fold(setOf(ExecutableKind.APP)) { kinds, usage ->
            when (usage) {
                is PrivilegedProductUsage.Chat -> kinds + ExecutableKind.WORKER
                is PrivilegedProductUsage.Pocket -> kinds + ExecutableKind.WORKER + ExecutableKind.WIDGET
                PrivilegedProductUsage.Collectibles -> kinds
            }
        }
}
