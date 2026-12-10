package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventCapture
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOriginProvider
import io.paritytech.polkadotapp.common.data.telemetry.HostMarkerReporter
import io.paritytech.polkadotapp.feature_products_impl.domain.notifications.baseExtras
import io.paritytech.polkadotapp.feature_products_impl.domain.notifications.originTags
import io.paritytech.polkadotapp.feature_products_impl.domain.notifications.testOrigin
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ProductId

class ProductPaymentTelemetryTest {
    private val product = ProductId.parse("acme.dot").getOrThrow()
    private val originProvider = mockk<HostEventOriginProvider> {
        every { current() } returns testOrigin
    }

    @Test
    fun `a failed payment names the product and the constant it stopped on`() {
        val events = captured { failed(product, "insufficient balance") }

        assertEquals(
            listOf(
                marker(
                    "failed",
                    HostEventLevel.WARNING,
                    mapOf("product" to "acme.dot", "reason" to "insufficient balance"),
                ),
            ),
            events,
        )
    }

    @Test
    fun `a request the host could not name is an error saying which of the two it was`() {
        val events = captured {
            requestFailed(product, PaymentRequestKind.PAYMENT, IllegalStateException())
            requestFailed(product, PaymentRequestKind.TOP_UP, IllegalStateException())
        }

        assertEquals(listOf("payment", "top_up"), events.map { it.tags["request"] })
        assertEquals(
            listOf(
                marker(
                    "request_failed",
                    HostEventLevel.ERROR,
                    mapOf(
                        "product" to "acme.dot",
                        "request" to "payment",
                        "error_type" to "java.lang.IllegalStateException",
                    ),
                ),
            ),
            events.take(1),
        )
    }

    @Test
    fun `a failed stream names which stream it was, and the balance stream names no product`() {
        val events = captured {
            streamFailed(PaymentStream.PAYMENT, IllegalStateException(), product)
            streamFailed(PaymentStream.TOP_UP, IllegalStateException(), product)
            streamFailed(PaymentStream.BALANCE, IllegalStateException())
        }

        assertEquals(listOf("payment", "top_up", "balance"), events.map { it.tags["stream"] })
        assertEquals(listOf("acme.dot", "acme.dot", null), events.map { it.tags["product"] })
        assertEquals(
            marker(
                "stream_failed",
                HostEventLevel.WARNING,
                mapOf("stream" to "balance", "error_type" to "java.lang.IllegalStateException"),
            ),
            events.last(),
        )
    }

    private fun captured(report: ProductPaymentTelemetry.() -> Unit): List<HostEvent> {
        val events = mutableListOf<HostEvent>()
        val capture = HostEventCapture { build -> build()?.let { events += it } }
        ProductPaymentTelemetry(HostMarkerReporter(originProvider, capture)).report()
        return events
    }

    private fun marker(name: String, level: HostEventLevel, tags: Map<String, String>) = HostEvent(
        name = "truapi.product_payment.$name",
        level = level,
        tags = originTags + tags,
        extras = baseExtras,
    )
}
