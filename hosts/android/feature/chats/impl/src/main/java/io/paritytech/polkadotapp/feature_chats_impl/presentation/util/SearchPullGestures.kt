package io.paritytech.polkadotapp.feature_chats_impl.presentation.util

// The bar follows the finger 1:1 up to a full pull, then at [RubberBand] of its travel, with no hard stop.
internal object SearchPullGestures {
    private const val RubberBand = 1f / 2f

    fun offset(pullPx: Float, fullPx: Float): Float =
        if (pullPx <= fullPx) pullPx else fullPx + (pullPx - fullPx) * RubberBand

    fun pull(offsetPx: Float, fullPx: Float): Float =
        if (offsetPx <= fullPx) offsetPx else fullPx + (offsetPx - fullPx) / RubberBand

    fun barVelocity(fingerVelocity: Float, offsetPx: Float, fullPx: Float): Float =
        if (offsetPx < fullPx) fingerVelocity else fingerVelocity * RubberBand
}
