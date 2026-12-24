package io.paritytech.polkadotapp.feature_products_impl.presentation.contentConfirm.di

import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.components.ViewModelComponent
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ContentConfirmationContextHolder
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmationContext

@Module
@InstallIn(ViewModelComponent::class)
class ContentConfirmationModule {
    @Provides
    fun provideContentConfirmationContext(
        holder: ContentConfirmationContextHolder,
    ): TrUAPIConfirmationContext<TrUAPIConfirmation.Content> {
        return requireNotNull(holder.get()) {
            "The content confirmation context is not set. The sheet was likely restored after process death."
        }
    }
}
