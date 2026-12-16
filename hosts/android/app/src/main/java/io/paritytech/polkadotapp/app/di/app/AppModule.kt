package io.paritytech.polkadotapp.app.di.app

import dagger.Binds
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import dagger.multibindings.IntoSet
import io.paritytech.polkadotapp.app.logging.SentryHostLogSink
import io.paritytech.polkadotapp.app.monitoring.DeviceReadingsInitializer
import io.paritytech.polkadotapp.app.monitoring.RealSentryMetricsCapture
import io.paritytech.polkadotapp.app.monitoring.SentryMetricsCapture
import io.paritytech.polkadotapp.app.root.RealActivityIntentProvider
import io.paritytech.polkadotapp.app.root.RealAppLifecycleObserver
import io.paritytech.polkadotapp.app.root.data.debug.RealIssueReportApi
import io.paritytech.polkadotapp.app.root.domain.debug.IssueReportApi
import io.paritytech.polkadotapp.app.root.network.RemoteConfigIdentityBackendUrlProvider
import io.paritytech.polkadotapp.app.telemetry.HostTelemetryEnabledProvider
import io.paritytech.polkadotapp.app.telemetry.RealHostEventCapture
import io.paritytech.polkadotapp.app.telemetry.RealHostEventOriginProvider
import io.paritytech.polkadotapp.app.telemetry.RealHostTelemetryEnabledProvider
import io.paritytech.polkadotapp.app.telemetry.RealSentryEventCapture
import io.paritytech.polkadotapp.app.telemetry.SentryEventCapture
import io.paritytech.polkadotapp.app.telemetry.SentryHostBreadcrumbRecorder
import io.paritytech.polkadotapp.common.data.network.IdentityBackendUrlProvider
import io.paritytech.polkadotapp.common.data.telemetry.CollapsingHostBreadcrumbRecorder
import io.paritytech.polkadotapp.common.data.telemetry.HostBreadcrumbRecorder
import io.paritytech.polkadotapp.common.data.telemetry.HostEventCapture
import io.paritytech.polkadotapp.common.data.telemetry.HostEventOriginProvider
import io.paritytech.polkadotapp.common.data.telemetry.HostLogSink
import io.paritytech.polkadotapp.common.presentation.ActivityIntentProvider
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.common.presentation.AppLifecycleObserver
import io.sentry.Sentry
import io.sentry.logger.ILoggerApi
import javax.inject.Singleton

@Module
@InstallIn(SingletonComponent::class)
internal interface AppModule {
    companion object {
        @Provides
        fun provideSentryLogger(): ILoggerApi = Sentry.logger()

        /**
         * One recorder for every caller, because a repeat collapses against the marker before
         * it and the core and the host routes have to agree on which that was.
         */
        @Provides
        @Singleton
        fun provideHostBreadcrumbRecorder(impl: SentryHostBreadcrumbRecorder): HostBreadcrumbRecorder =
            CollapsingHostBreadcrumbRecorder(impl)
    }

    @Binds
    fun bindIssueReportApi(impl: RealIssueReportApi): IssueReportApi

    @Binds
    fun bindActivityIntentProvider(impl: RealActivityIntentProvider): ActivityIntentProvider

    @Binds
    @Singleton
    fun bindAppLifecycleObserver(impl: RealAppLifecycleObserver): AppLifecycleObserver

    @Binds
    @Singleton
    fun bindIdentityBackendUrlProvider(impl: RemoteConfigIdentityBackendUrlProvider): IdentityBackendUrlProvider

    @Binds
    @IntoSet
    fun bindDeviceReadingsInitializer(impl: DeviceReadingsInitializer): AppInitializer

    @Binds
    fun bindHostEventCapture(impl: RealHostEventCapture): HostEventCapture

    @Binds
    fun bindHostLogSink(impl: SentryHostLogSink): HostLogSink

    @Binds
    fun bindSentryEventCapture(impl: RealSentryEventCapture): SentryEventCapture

    @Binds
    fun bindSentryMetricsCapture(impl: RealSentryMetricsCapture): SentryMetricsCapture

    @Binds
    fun bindHostTelemetryEnabledProvider(
        impl: RealHostTelemetryEnabledProvider,
    ): HostTelemetryEnabledProvider

    @Binds
    fun bindHostEventOriginProvider(impl: RealHostEventOriginProvider): HostEventOriginProvider
}
