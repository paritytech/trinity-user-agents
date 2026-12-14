package io.paritytech.polkadotapp.feature_settings_impl.presentation.backup.mnemonic

import dagger.hilt.android.lifecycle.HiltViewModel
import io.novasama.substrate_sdk_android.encrypt.mnemonic.Mnemonic
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.loading.dataOrNull
import io.paritytech.polkadotapp.common.presentation.loading.mapLoading
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.stateInBackground
import io.paritytech.polkadotapp.common.utils.withLoading
import io.paritytech.polkadotapp.design.components.mnemonic.model.Word
import io.paritytech.polkadotapp.design.components.mnemonic.model.toWordList
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.ConfirmMnemonicPayload
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.parcel.toParcelable
import io.paritytech.polkadotapp.feature_settings_impl.SettingsRouter
import io.paritytech.polkadotapp.feature_settings_impl.domain.interactors.MnemonicRevealInteractor
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject

@HiltViewModel
class MnemonicRevealViewModel @Inject constructor(
    private val router: SettingsRouter,
    private val interactor: MnemonicRevealInteractor
) : BaseViewModel() {
    private val mnemonic: StateFlow<LoadingState<Mnemonic>> = flowOf { interactor.getMnemonic() }
        .withLoading("MnemonicReveal")
        .stateInBackground(SharingStarted.Eagerly, LoadingState.Loading)

    val words: StateFlow<LoadingState<ImmutableList<Word>>> = mnemonic
        .mapLoading { it.wordList.toWordList().toImmutableList() }
        .stateIn(this, SharingStarted.Eagerly, LoadingState.Loading)

    val isMnemonicHidden: StateFlow<Boolean>
        field = MutableStateFlow(true)

    val isWrittenDownActionVisible: StateFlow<Boolean> = interactor.observeIsFirstTimePhraseConfirmationRelevant()
        .map { isRelevant -> isRelevant.getOrNull() == true }
        .stateIn(this, SharingStarted.Eagerly, false)

    fun back() {
        router.back()
    }

    fun revealMnemonic() {
        isMnemonicHidden.value = false
    }

    fun onWrittenDown() {
        val shownMnemonic = mnemonic.value.dataOrNull ?: return
        if (isMnemonicHidden.value) return

        val payload = ConfirmMnemonicPayload(shownMnemonic.toParcelable(), ConfirmMnemonicPayload.Purpose.CONFIRM_BACKUP)
        router.openConfirmMnemonic(payload)
    }
}
