package io.paritytech.polkadotapp.feature_products_impl.domain.paymentRequest

import io.paritytech.polkadotapp.chains.network.binding.intoBalance
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test
import uniffi.truapi.ProductId

class PaymentRequestContextHolderTest {
    private val holder = PaymentRequestContextHolder()

    private val confirm = context(PaymentRequestStep.Confirm)
    private val privacyWarning = context(PaymentRequestStep.PrivacyWarning)

    @Test
    fun `the next prompt's context survives when the previous prompt clears late`() {
        holder.set(confirm)
        holder.set(privacyWarning)

        holder.clear(confirm)

        assertSame(privacyWarning, holder.get())
    }

    @Test
    fun `the holder is empty when a prompt clears its own context`() {
        holder.set(confirm)

        holder.clear(confirm)

        assertNull(holder.get())
    }

    private fun context(step: PaymentRequestStep) = PaymentRequestContext(
        productId = ProductId.parse("product.dot").getOrThrow(),
        amount = 10.toBigInteger().intoBalance(),
        step = step,
    )
}
