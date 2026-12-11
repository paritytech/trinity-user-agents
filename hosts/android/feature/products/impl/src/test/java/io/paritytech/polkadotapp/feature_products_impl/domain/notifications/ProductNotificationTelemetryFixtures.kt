package io.paritytech.polkadotapp.feature_products_impl.domain.notifications

import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOrigin

/** The build both telemetry suites describe to the table. */
internal val testOrigin = HostEventOrigin(
    appVariant = "nightly",
    appFlavor = "gp",
    nativeAppVersion = "1.2.3",
    platform = "android",
    osVersion = "35",
    appBuild = 42,
)

/** What [testOrigin] becomes in a marker event, which is the table's shared host origin group. */
internal val originTags = mapOf(
    "host.platform" to "android",
    "host.app_variant" to "nightly",
    "host.app_flavor" to "gp",
    "host.native_app_version" to "1.2.3",
    "host.os_version" to "35",
)

/** What [testOrigin] becomes in a step event, which names the product instead of the OS. */
internal val productTags = mapOf(
    "host.platform" to "android",
    "host.app_variant" to "nightly",
    "host.app_flavor" to "gp",
    "host.native_app_version" to "1.2.3",
    "product_notification.product_id" to "acme.dot",
)

internal val baseExtras = mapOf<String, Any>("host.app_build" to 42L)

/**
 * The event the table builds for a product notification signal, spelled out key by key.
 *
 * Every origin key is written here rather than read back from the record, so a key the host stops
 * offering, or one the table never declared, fails the test that asserts it.
 */
internal fun productNotificationMarker(
    name: String,
    level: HostEventLevel,
    tags: Map<String, String>,
    extras: Map<String, Any> = emptyMap(),
) = HostEvent(
    name = "truapi.product_notification.$name",
    level = level,
    tags = originTags + tags,
    extras = baseExtras + extras,
)
