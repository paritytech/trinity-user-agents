package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal

import androidx.compose.runtime.Immutable
import io.paritytech.polkadotapp.feature_usernames_api.presentation.MIN_USERNAME_LENGTH
import kotlinx.collections.immutable.ImmutableList

enum class NameStatus { IDLE, TOO_SHORT, CHECKING, AVAILABLE, TAKEN, INVALID, FAILED }

enum class HintTone { QUIET, WAITING, GOOD, BAD }

/** How the check of a name goes, said under it. A generated name is only spoken of when it turns out taken. */
enum class NameHint(val tone: HintTone) {
    TOO_SHORT(HintTone.QUIET),
    CHECKING(HintTone.WAITING),
    AVAILABLE(HintTone.GOOD),
    TAKEN(HintTone.BAD),
    INVALID(HintTone.BAD),
    FAILED(HintTone.QUIET),
    CREATING(HintTone.WAITING),
    CHECK_FAILED_RETRY(HintTone.BAD),
    NEW_NUMBER(HintTone.QUIET),
    NOT_CREATED(HintTone.BAD)
}

/** Making the account after Continue. While it runs the screen holds still. */
sealed interface AccountCreation {
    data object Idle : AccountCreation

    data object Running : AccountCreation

    data class Stopped(val hint: NameHint) : AccountCreation
}

@Immutable
data class MinimalOnboardingState(
    val name: String,
    val digits: Int,
    val suggestions: ImmutableList<String>,
    val rerollCount: Int,
    /** Counts names landing from the dice or a suggestion, so the screen can let them settle into place. */
    val landings: Int,
    val isGenerated: Boolean,
    val status: NameStatus,
    val creation: AccountCreation,
) {
    val isCreating: Boolean
        get() = creation == AccountCreation.Running

    val canContinue: Boolean
        get() = name.length >= MIN_USERNAME_LENGTH && !isCreating && when (status) {
            NameStatus.TOO_SHORT, NameStatus.TAKEN, NameStatus.INVALID -> false
            NameStatus.CHECKING -> isGenerated
            NameStatus.IDLE, NameStatus.AVAILABLE, NameStatus.FAILED -> true
        }

    val hint: NameHint?
        get() = when (creation) {
            AccountCreation.Running -> NameHint.CREATING
            is AccountCreation.Stopped -> creation.hint
            AccountCreation.Idle -> nameHint
        }

    private val nameHint: NameHint?
        get() = when (status) {
            NameStatus.IDLE -> null
            NameStatus.TOO_SHORT -> NameHint.TOO_SHORT
            NameStatus.CHECKING -> NameHint.CHECKING.unlessGenerated()
            NameStatus.AVAILABLE -> NameHint.AVAILABLE.unlessGenerated()
            NameStatus.TAKEN -> NameHint.TAKEN
            NameStatus.INVALID -> NameHint.INVALID
            NameStatus.FAILED -> NameHint.FAILED.unlessGenerated()
        }

    private fun NameHint.unlessGenerated(): NameHint? = takeUnless { isGenerated }
}
