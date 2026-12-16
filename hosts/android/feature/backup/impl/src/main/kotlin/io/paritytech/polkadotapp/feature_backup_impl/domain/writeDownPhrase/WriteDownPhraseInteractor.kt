package io.paritytech.polkadotapp.feature_backup_impl.domain.writeDownPhrase

import io.novasama.substrate_sdk_android.encrypt.mnemonic.Mnemonic
import io.novasama.substrate_sdk_android.encrypt.mnemonic.MnemonicCreator
import javax.inject.Inject

class WriteDownPhraseInteractor @Inject constructor() {
    fun generatePhrase(): Mnemonic = MnemonicCreator.randomMnemonic(Mnemonic.Length.TWELVE)
}
