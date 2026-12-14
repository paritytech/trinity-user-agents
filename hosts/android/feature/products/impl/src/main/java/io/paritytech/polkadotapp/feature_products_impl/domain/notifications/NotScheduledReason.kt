package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

/** Which step of a booking failed. */
enum class NotScheduledReason(val value: String) {
    ID_COLLISION("id_collision"),
    ADD_FAILED("add_failed"),
    STORE_FAILED("store_failed"),
    READ_FAILED("read_failed"),
}
