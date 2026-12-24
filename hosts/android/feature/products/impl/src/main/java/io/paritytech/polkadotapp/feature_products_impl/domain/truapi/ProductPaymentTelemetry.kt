package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.data.telemetry.HostMarkerReporter
import uniffi.truapi.CoreAttribute
import uniffi.truapi.CoreAttributeValue
import uniffi.truapi.CoreMarker
import uniffi.truapi.ProductId
import javax.inject.Inject

/** Which of the two a product asked for. */
enum class PaymentRequestKind(val value: String) {
    PAYMENT("payment"),
    TOP_UP("top_up"),
}

/** Which stream a product reads payment state from. */
enum class PaymentStream(val value: String) {
    PAYMENT("payment"),
    TOP_UP("top_up"),
    BALANCE("balance"),
}

/**
 * Reports the payment signals the core's marker table names.
 *
 * The table settles each signal's name, the level it lands at and which of the offered attributes survive, so what is
 * offered here is only what this host knows about the failure.
 */
class ProductPaymentTelemetry @Inject constructor(
    private val markers: HostMarkerReporter,
) {
    /** A payment ran its course and ended in a failed status, on [reason], one of the host's own constants. */
    fun failed(productId: ProductId, reason: String) {
        markers.report(
            CoreMarker.PRODUCT_PAYMENT_FAILED,
            listOf(
                CoreAttribute("product", CoreAttributeValue.Text(productId.value)),
                CoreAttribute("reason", CoreAttributeValue.Text(reason)),
            ),
        )
    }

    /** A request the host has no case for, so the product was answered that the failure is unknown. */
    fun requestFailed(productId: ProductId, request: PaymentRequestKind, error: Throwable) {
        markers.report(
            CoreMarker.PRODUCT_PAYMENT_REQUEST_FAILED,
            listOf(
                CoreAttribute("product", CoreAttributeValue.Text(productId.value)),
                CoreAttribute("request", CoreAttributeValue.Text(request.value)),
                CoreAttribute("error_type", CoreAttributeValue.Text(error.javaClass.name)),
            ),
        )
    }

    /**
     * A stream failed, so the product was answered that the state is unavailable. The balance stream is the one that
     * names no product.
     */
    fun streamFailed(stream: PaymentStream, error: Throwable, productId: ProductId? = null) {
        markers.report(
            CoreMarker.PRODUCT_PAYMENT_STREAM_FAILED,
            buildList {
                add(CoreAttribute("stream", CoreAttributeValue.Text(stream.value)))
                add(CoreAttribute("error_type", CoreAttributeValue.Text(error.javaClass.name)))
                productId?.let { add(CoreAttribute("product", CoreAttributeValue.Text(it.value))) }
            },
        )
    }
}
