package io.paritytech.polkadotapp.feature_products_api.model

import uniffi.truapi.ExecutableKind
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId
import uniffi.truapi.Stack
import uniffi.truapi.productIdName

/** The products the stack names as part of the host, read by what the host uses each for. With no stack, there are none. */
object PrivilegedProducts {
    data class Chat(val productId: ProductId, val roomId: String, val name: String)

    data class Card(val productId: ProductId, val cardId: String, val title: String)

    data class RefreshTarget(val productId: ProductId, val kinds: Set<ExecutableKind>)

    /** The chats the host places, listed on first run and left by nobody. */
    fun chats(stack: Stack?): List<Chat> = entries(stack).flatMap { entry ->
        entry.usages.filterIsInstance<PrivilegedProductUsage.Chat>()
            .map { Chat(entry.productId, it.chat.roomId, it.chat.name) }
    }

    /** The cards the host pins in the Pocket, removable by nobody. */
    fun pinnedCards(stack: Stack?): List<Card> = entries(stack).flatMap { entry ->
        entry.usages.filterIsInstance<PrivilegedProductUsage.Pocket>()
            .map { Card(entry.productId, it.card.cardId, it.card.title) }
    }

    /** The product that fills the Collectibles slot, if the stack has one. */
    fun collectibles(stack: Stack?): ProductId? = entries(stack)
        .firstOrNull { entry -> PrivilegedProductUsage.Collectibles in entry.usages }
        ?.productId

    /** The game, Jollity, if the stack names it. */
    fun game(stack: Stack?): ProductId? = entries(stack)
        .firstOrNull { entry -> productIdName(entry.productId) == GAME_LABEL }
        ?.productId

    /** Every privileged product with the archives to download before anything opens it. */
    fun refreshTargets(stack: Stack?): List<RefreshTarget> = entries(stack).map { entry ->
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

    private fun entries(stack: Stack?) = stack?.privilegedProducts().orEmpty()

    private const val GAME_LABEL = "dim2"
}
