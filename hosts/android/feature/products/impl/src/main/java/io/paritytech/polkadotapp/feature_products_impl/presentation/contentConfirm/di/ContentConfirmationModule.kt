package io.paritytech.polkadotapp.feature_products_impl.presentation.contentConfirm.di

import dagger.Module
import dagger.Provides
import dagger.hilt.InstallIn
import dagger.hilt.android.components.ViewModelComponent
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ContentConfirmationContext
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ContentConfirmationContextHolder

@Module
@InstallIn(ViewModelComponent::class)
class ContentConfirmationModule {
    @Provides
    fun provideContentConfirmationContext(holder: ContentConfirmationContextHolder): ContentConfirmationContext {
        return requireNotNull(holder.get()) {
            "ContentConfirmationContext is not set. The sheet was likely restored after process death."
        }
    }
}
