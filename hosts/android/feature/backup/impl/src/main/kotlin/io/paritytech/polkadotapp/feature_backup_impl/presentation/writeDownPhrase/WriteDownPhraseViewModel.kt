package io.paritytech.polkadotapp.feature_backup_impl.presentation.writeDownPhrase

import dagger.hilt.android.lifecycle.HiltViewModel
import io.novasama.substrate_sdk_android.encrypt.mnemonic.Mnemonic
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.design.components.mnemonic.model.Word
import io.paritytech.polkadotapp.design.components.mnemonic.model.toWordList
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.ConfirmMnemonicPayload
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.parcel.toParcelable
import io.paritytech.polkadotapp.feature_backup_impl.BackupRouter
import io.paritytech.polkadotapp.feature_backup_impl.domain.writeDownPhrase.WriteDownPhraseInteractor
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList
import javax.inject.Inject

@HiltViewModel
class WriteDownPhraseViewModel @Inject constructor(
    interactor: WriteDownPhraseInteractor,
    private val router: BackupRouter,
) : BaseViewModel() {
    // Nothing is saved before the phrase is confirmed, so a recreated screen simply shows a new phrase.
    private val mnemonic: Mnemonic = interactor.generatePhrase()

    val words: ImmutableList<Word> = mnemonic.wordList.toWordList().toImmutableList()

    fun onWrittenDown() {
        val payload = ConfirmMnemonicPayload(mnemonic.toParcelable(), ConfirmMnemonicPayload.Purpose.CREATE_WALLET)

        router.openConfirmMnemonic(payload)
    }

    fun onBackClick() {
        router.back()
    }
}
