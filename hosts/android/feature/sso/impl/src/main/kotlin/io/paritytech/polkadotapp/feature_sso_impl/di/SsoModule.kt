package io.paritytech.polkadotapp.feature_sso_impl.di

import dagger.Binds
import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.components.SingletonComponent
import dagger.multibindings.IntoSet
import io.paritytech.polkadotapp.common.presentation.deeplink.DeepLinkHandler
import io.paritytech.polkadotapp.feature_scan_api.domain.DeeplinkScanContentParser
import io.paritytech.polkadotapp.feature_scan_api.domain.ScanContentParser
import io.paritytech.polkadotapp.feature_sso_api.di.SsoPairing
import io.paritytech.polkadotapp.feature_sso_api.domain.OwnDevicesJournal
import io.paritytech.polkadotapp.feature_sso_impl.data.RealOwnDevicesJournal
import io.paritytech.polkadotapp.feature_sso_impl.deeplink.PairDeepLinkHandler

@Module
@InstallIn(SingletonComponent::class)
internal interface SsoModule {
    @Binds
    fun bindOwnDevicesJournal(impl: RealOwnDevicesJournal): OwnDevicesJournal

    @Binds
    @IntoSet
    fun bindPairDeepLinkHandlerIntoSet(impl: PairDeepLinkHandler): DeepLinkHandler

    @Binds
    @SsoPairing
    fun bindPairDeepLinkHandler(impl: PairDeepLinkHandler): DeepLinkHandler

    companion object {
        @Provides
        @IntoSet
        fun provideSsoPairingScanContentParser(
            handler: PairDeepLinkHandler,
        ): ScanContentParser = DeeplinkScanContentParser(handler)
    }
}
