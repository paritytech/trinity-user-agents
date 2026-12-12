package io.paritytech.polkadotapp.app.telemetry

import android.os.Build
import io.paritytech.polkadotapp.app.BuildConfig
import io.paritytech.polkadotapp.common.data.telemetry.HostBreadcrumbRecorder
import io.paritytech.polkadotapp.common.data.telemetry.HostEvent
import io.paritytech.polkadotapp.common.data.telemetry.HostEventCapture
import io.paritytech.polkadotapp.common.data.telemetry.HostEventLevel
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOrigin
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOriginProvider
import io.paritytech.polkadotapp.common.utils.FeatureOption
import io.paritytech.polkadotapp.common.utils.isEnabled
import io.sentry.Sentry
import io.sentry.SentryEvent
import io.sentry.SentryLevel
import io.sentry.protocol.Message
import javax.inject.Inject

internal fun interface HostTelemetryEnabledProvider {
    fun isEnabled(): Boolean
}

internal class RealHostTelemetryEnabledProvider @Inject constructor() : HostTelemetryEnabledProvider {
    override fun isEnabled(): Boolean = FeatureOption.HOST_TELEMETRY.isEnabled
}

internal fun interface SentryEventCapture {
    fun capture(event: SentryEvent)
}

internal class RealSentryEventCapture @Inject constructor() : SentryEventCapture {
    override fun capture(event: SentryEvent) {
        Sentry.captureEvent(event)
    }
}

internal class RealHostEventCapture @Inject constructor(
    private val enabledProvider: HostTelemetryEnabledProvider,
    private val sentryCapture: SentryEventCapture,
    private val breadcrumbs: HostBreadcrumbRecorder,
) : HostEventCapture {
    override fun capture(event: () -> HostEvent?) {
        if (enabledProvider.isEnabled()) {
            val hostEvent = event() ?: return
            // The trail a later crash carries. A host marker is on it as well as in its
            // own group, since a crash is read by what came before it.
            breadcrumbs.record(hostEvent.name, hostEvent.level, hostEvent.tags + hostEvent.extras)
            // One group per event name. Sentry would otherwise group these by the stack
            // trace it attaches, which splits one name across several groups.
            sentryCapture.capture(hostEvent.toSentryEvent(fingerprint = listOf(hostEvent.name)))
        }
    }
}

internal class RealHostEventOriginProvider @Inject constructor() : HostEventOriginProvider {
    override fun current() = HostEventOrigin(
        appVariant = BuildConfig.BUILD_TYPE,
        appFlavor = BuildConfig.FLAVOR,
        nativeAppVersion = BuildConfig.VERSION_NAME,
        platform = "android",
        osVersion = Build.VERSION.RELEASE,
        appBuild = BuildConfig.VERSION_CODE.toLong(),
    )
}

private fun HostEvent.toSentryEvent(fingerprint: List<String>) = SentryEvent().apply {
    message = Message().apply { formatted = name }
    fingerprints = fingerprint
    level = this@toSentryEvent.level.toSentryLevel()
    logger = HOST_TELEMETRY_LOGGER
    this@toSentryEvent.tags.forEach(::setTag)
    this@toSentryEvent.extras.forEach(::setExtra)
}

/** The level a captured event and a breadcrumb both carry. */
internal fun HostEventLevel.toSentryLevel() = when (this) {
    HostEventLevel.WARNING -> SentryLevel.WARNING
    HostEventLevel.ERROR -> SentryLevel.ERROR
}

private const val HOST_TELEMETRY_LOGGER = "host.telemetry"
