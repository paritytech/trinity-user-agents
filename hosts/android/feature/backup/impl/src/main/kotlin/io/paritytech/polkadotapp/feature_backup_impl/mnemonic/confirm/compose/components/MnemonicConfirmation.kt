package io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.compose.components

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import io.paritytech.polkadotapp.design.components.mnemonic.MnemonicWord
import io.paritytech.polkadotapp.design.components.mnemonic.model.Word
import io.paritytech.polkadotapp.design.components.spacer.VerticalSpacer
import io.paritytech.polkadotapp.design.components.surface.PolkadotSurface
import io.paritytech.polkadotapp.design.components.text.NovaText
import io.paritytech.polkadotapp.design.theme.PolkadotTheme
import io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.models.ConfirmationState
import io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.models.PhraseSlot
import io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.models.toPhraseSlots
import io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.models.unplacedWords
import kotlinx.collections.immutable.ImmutableList
import kotlinx.collections.immutable.toImmutableList
import io.paritytech.polkadotapp.common.R as RCommon

private const val SLOT_COLUMN_COUNT = 3
private const val EMPTY_SLOT_INDEX_ALPHA = 0.5f
private val NEXT_SLOT_BORDER_WIDTH = 1.dp

@Composable
fun MnemonicConfirmation(
    confirmationState: ConfirmationState,
    onAdd: (Word) -> Unit,
    onRemove: (Word) -> Unit
) {
    val slots = remember(confirmationState) { confirmationState.toPhraseSlots() }
    val unplacedWords = remember(confirmationState) { confirmationState.unplacedWords() }

    PhraseSlotGrid(slots = slots, onPlacedWordClick = onRemove)

    VerticalSpacer { extraLarge }

    if (confirmationState.placedCount > 0) {
        PutBackHint()

        VerticalSpacer { extraLarge }
    }

    if (unplacedWords.isNotEmpty()) {
        PhraseWordBank(words = unplacedWords, onWordClick = onAdd)

        VerticalSpacer { extraLarge }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PhraseSlotGrid(slots: ImmutableList<PhraseSlot>, onPlacedWordClick: (Word) -> Unit) {
    PolkadotSurface(
        modifier = Modifier
            .padding(horizontal = PolkadotTheme.spacings.extraSmall)
            .fillMaxWidth(),
        color = PolkadotTheme.colors.bg.surface.container,
        shape = PolkadotTheme.shapes.medium
    ) {
        FlowRow(
            modifier = Modifier.padding(PolkadotTheme.spacings.extraMedium),
            maxItemsInEachRow = SLOT_COLUMN_COUNT,
            horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.tiny),
            verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.tiny)
        ) {
            slots.forEach { slot ->
                val slotBorder = nextSlotBorder(slot.isNext)

                PhraseSlotChip(
                    modifier = Modifier.weight(1f).then(slotBorder),
                    slot = slot,
                    onPlacedWordClick = onPlacedWordClick
                )
            }
        }
    }
}

@Composable
private fun PhraseSlotChip(modifier: Modifier, slot: PhraseSlot, onPlacedWordClick: (Word) -> Unit) {
    val placedWord = slot.word
    val slotIndexColor = slotIndexColor(isPlaced = placedWord != null)

    MnemonicWord(
        modifier = modifier,
        index = slot.position,
        word = placedWord?.value.orEmpty(),
        onClick = placedWord?.let { { onPlacedWordClick(it) } },
        indexColor = slotIndexColor
    )
}

@Composable
private fun slotIndexColor(isPlaced: Boolean): Color {
    val indexColor = PolkadotTheme.colors.fg.secondary

    return if (isPlaced) indexColor else indexColor.copy(alpha = EMPTY_SLOT_INDEX_ALPHA)
}

@Composable
private fun nextSlotBorder(isNext: Boolean): Modifier = if (isNext) {
    Modifier.border(NEXT_SLOT_BORDER_WIDTH, PolkadotTheme.colors.fg.primary, PolkadotTheme.shapes.large)
} else {
    Modifier
}

@Composable
private fun PutBackHint() {
    NovaText(
        text = stringResource(RCommon.string.confirm_phrase_put_back_hint),
        style = PolkadotTheme.typography.body.medium,
        color = PolkadotTheme.colors.fg.secondary,
        textAlign = TextAlign.Center
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PhraseWordBank(words: ImmutableList<Word>, onWordClick: (Word) -> Unit) {
    FlowRow(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.extraSmall, Alignment.CenterHorizontally),
        verticalArrangement = Arrangement.spacedBy(PolkadotTheme.spacings.extraSmall)
    ) {
        words.forEach { word ->
            key(word.index) {
                WordBankChip(word = word, onWordClick = onWordClick)
            }
        }
    }
}

@Composable
private fun WordBankChip(word: Word, onWordClick: (Word) -> Unit) {
    PolkadotSurface(
        shape = PolkadotTheme.shapes.large,
        color = PolkadotTheme.colors.bg.surface.container,
        onClick = { onWordClick(word) }
    ) {
        NovaText(
            modifier = Modifier.padding(
                horizontal = PolkadotTheme.spacings.extraMedium,
                vertical = PolkadotTheme.spacings.tiny
            ),
            text = word.value,
            style = PolkadotTheme.typography.body.large,
            color = PolkadotTheme.colors.fg.primary
        )
    }
}

@Preview
@Composable
private fun MnemonicConfirmationPreview() {
    PolkadotTheme {
        Column {
            MnemonicConfirmation(
                confirmationState = ConfirmationState(
                    addedWords = List(3) { Word(it, "word$it") }.toImmutableList(),
                    allWords = List(12) { Word(it, "word$it") }.toImmutableList(),
                ),
                onAdd = {},
                onRemove = {}
            )
        }
    }
}
