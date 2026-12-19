package io.paritytech.polkadotapp.feature_chats_impl.domain.models

/**
 * The state of each end of the messages a room shows. A room whose product keeps its messages shows a window that
 * pages; every other room shows all its messages, so both ends are [Edge.END].
 */
data class ChatPagingState(
    val older: Edge,
    val newer: Edge,
) {
    enum class Edge {
        /** A page for this end is on its way. */
        LOADING,

        /** The room has more messages past this end. */
        MORE,

        /** The room has no message past this end. */
        END,

        /** The last page for this end failed. The feed asks it again when the user comes near. */
        FAILED,
    }

    companion object {
        val COMPLETE = ChatPagingState(older = Edge.END, newer = Edge.END)
    }
}
