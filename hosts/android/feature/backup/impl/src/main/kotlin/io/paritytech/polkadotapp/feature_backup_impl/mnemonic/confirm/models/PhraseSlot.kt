package io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.models

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.design.components.mnemonic.model.Word
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList

@Immutable
data class PhraseSlot(
    val position: Int,
    val word: Word?,
    val isNext: Boolean,
)

fun ConfirmationState.toPhraseSlots(): ImmutableList<PhraseSlot> {
    val slots = List(totalCount) { index ->
        PhraseSlot(position = index + 1, word = addedWords.getOrNull(index), isNext = index == placedCount)
    }

    return slots.toImmutableList()
}

fun ConfirmationState.unplacedWords(): ImmutableList<Word> {
    val placedWords = addedWords.toSet()

    return allWords.filterNot(placedWords::contains).toImmutableList()
}
