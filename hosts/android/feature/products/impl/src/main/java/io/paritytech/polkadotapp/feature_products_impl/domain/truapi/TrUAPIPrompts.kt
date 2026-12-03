package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts

/** One host screen a product is waiting on: what it shows, and the answer it gives. */
class TrUAPIPrompt<Q, A>(val question: Q, unanswered: A, notShown: A = unanswered) : HostPrompt<A>(unanswered, notShown)

/** Shows one kind of host screen at a time for a product and waits for its answer. */
abstract class TrUAPIPrompts<Q, A>(private val unanswered: A, private val notShown: A = unanswered) :
    HostPrompts<TrUAPIPrompt<Q, A>>() {
    suspend fun ask(question: Q): A = show(TrUAPIPrompt(question, unanswered, notShown)).await()
}
