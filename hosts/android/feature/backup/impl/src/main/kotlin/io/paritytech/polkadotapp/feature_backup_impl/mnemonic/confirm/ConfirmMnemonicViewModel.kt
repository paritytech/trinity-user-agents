package io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm

import androidx.lifecycle.SavedStateHandle
import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.presentation.ui.errors.UnexpectedPresentationError
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.design.components.mnemonic.model.Word
import io.paritytech.polkadotapp.design.components.mnemonic.model.toWordList
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.ConfirmMnemonicPayload
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.parcel.fromParcelable
import io.paritytech.polkadotapp.feature_backup_impl.BackupRouter
import io.paritytech.polkadotapp.feature_backup_impl.domain.confirmMnemonic.ConfirmMnemonicInteractor
import io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.models.ConfirmationState
import io.paritytech.polkadotapp.feature_backup_impl.presentation.error.WrongMnemonicPresentationError
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import javax.inject.Inject

@HiltViewModel
class ConfirmMnemonicViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val router: BackupRouter,
    private val interactor: ConfirmMnemonicInteractor,
) : BaseViewModel() {
    private val payload: ConfirmMnemonicPayload = savedStateHandle.getPayload()
    private val mnemonic = payload.mnemonic.fromParcelable()

    val confirmationState: StateFlow<ConfirmationState>
        field = MutableStateFlow(initialConfirmationState())

    val inProgress: StateFlow<Boolean>
        field = MutableStateFlow(false)

    fun onBackClick() {
        if (inProgress.value) return

        router.back()
    }

    // A second tap can land before the chip leaves the word bank.
    fun onAdd(word: Word) {
        if (inProgress.value || word in confirmationState.value.addedWords) return

        val updatedState = confirmationState.updateAndGet { it.copy(addedWords = (it.addedWords + word).toImmutableList()) }
        if (updatedState.isComplete) onContinue()
    }

    fun onRemove(word: Word) {
        if (inProgress.value) return

        confirmationState.update { it.copy(addedWords = (it.addedWords - word).toImmutableList()) }
    }

    fun onContinue() {
        if (!isEnteredCorrectly()) {
            showPresentationError(WrongMnemonicPresentationError())
            return
        }
        if (!inProgress.compareAndSet(expect = false, update = true)) return

        launchUnit { completeConfirmation() }
    }

    private fun initialConfirmationState(): ConfirmationState {
        val shuffledWords = mnemonic.wordList.shuffled().toWordList().toImmutableList()

        return ConfirmationState(allWords = shuffledWords)
    }

    private fun isEnteredCorrectly(): Boolean {
        val enteredWords = confirmationState.value.addedWords.map(Word::value)

        return enteredWords == mnemonic.wordList
    }

    private suspend fun completeConfirmation() {
        purposeAction()
            .logFailure("Completing the confirmed phrase for ${payload.purpose} failed")
            .onSuccess { finish() }
            .onFailure { error ->
                inProgress.value = false
                showPresentationError(UnexpectedPresentationError(error))
            }
    }

    private suspend fun purposeAction(): Result<Unit> = when (payload.purpose) {
        ConfirmMnemonicPayload.Purpose.CREATE_WALLET -> interactor.createWallet(mnemonic.entropy)
        ConfirmMnemonicPayload.Purpose.CONFIRM_BACKUP -> interactor.confirmPhraseWrittenDown()
    }

    private fun finish() = when (payload.purpose) {
        ConfirmMnemonicPayload.Purpose.CREATE_WALLET -> router.returnCreatedWallet()
        ConfirmMnemonicPayload.Purpose.CONFIRM_BACKUP -> router.returnToBackupStatus()
    }
}
