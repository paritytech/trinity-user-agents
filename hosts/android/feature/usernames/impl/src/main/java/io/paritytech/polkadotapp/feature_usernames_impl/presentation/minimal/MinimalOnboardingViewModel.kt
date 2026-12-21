package io.paritytech.polkadotapp.feature_usernames_impl.presentation.minimal

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.design.theme.AppTheme
import io.paritytech.polkadotapp.design.theme.AppThemeSelector
import io.paritytech.polkadotapp.feature_usernames_api.domain.model.AccountOnboardingStatus
import io.paritytech.polkadotapp.feature_usernames_api.presentation.MIN_USERNAME_LENGTH
import io.paritytech.polkadotapp.feature_usernames_impl.domain.error.UsernameFlowError
import io.paritytech.polkadotapp.feature_usernames_impl.domain.minimalOnboarding.MinimalOnboardingInteractor
import io.paritytech.polkadotapp.feature_usernames_impl.domain.model.ClaimUsernameOutcome
import io.paritytech.polkadotapp.feature_usernames_impl.domain.model.UsernameAvailabilityState
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.UsernamesRouter
import io.paritytech.polkadotapp.feature_usernames_impl.presentation.claim.ClaimUsernamePayload
import kotlinx.collections.immutable.toImmutableList
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import javax.inject.Inject
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds

private const val SUGGESTION_COUNT = 3
private const val MIN_DIGITS = 1
private const val MAX_DIGITS = 99
private val TYPED_NAME_PAUSE = 380.milliseconds

/**
 * One screen that asks for a name and a theme together, the theme picked on the theme line.
 *
 * Every name is checked with the backend. When the number shown is not among the free ones for the name, it moves to
 * one that is, unless the person typed that number: then the name reads as taken.
 *
 * Continue makes the account and claims the name from here. Without a wallet yet, the wallet is made on the backup
 * screens first, as the claim screen does it, and the name is claimed once they hand the wallet back.
 */
@HiltViewModel
class MinimalOnboardingViewModel @Inject constructor(
    private val router: UsernamesRouter,
    private val interactor: MinimalOnboardingInteractor,
    private val appThemeSelector: AppThemeSelector,
) : BaseViewModel() {
    val initialTheme: AppTheme = AppTheme.Designed.Tokyo

    private val mutableState = MutableStateFlow(
        UsernameSuggestions.name().let { name ->
            MinimalOnboardingState(
                name = name,
                digits = UsernameSuggestions.digits(),
                suggestions = UsernameSuggestions.names(SUGGESTION_COUNT, excluding = name).toImmutableList(),
                rerollCount = 0,
                landings = 0,
                isGenerated = true,
                status = NameStatus.IDLE,
                creation = AccountCreation.Idle
            )
        }
    )
    val state: StateFlow<MinimalOnboardingState> = mutableState.asStateFlow()

    private var checkJob: Job? = null
    private var digitsTyped = false
    private var freeDigits: FreeDigits? = null
    private var awaitingWallet: ShownName? = null

    init {
        appThemeSelector.select(initialTheme)
        check()
        observeOnboardingStatus()
    }

    fun onThemeSettled(theme: AppTheme) {
        appThemeSelector.select(theme)
    }

    fun onReroll() {
        digitsTyped = false
        mutableState.update {
            it.copy(
                name = UsernameSuggestions.name(),
                digits = UsernameSuggestions.digits(),
                rerollCount = it.rerollCount + 1,
                creation = AccountCreation.Idle
            )
        }
        land()
    }

    fun onSuggestionPicked(name: String) {
        mutableState.update { it.copy(name = name, creation = AccountCreation.Idle) }
        land()
    }

    fun onNameChanged(text: String) {
        mutableState.update {
            it.copy(name = UsernameSuggestions.clean(text), isGenerated = false, creation = AccountCreation.Idle)
        }
        check()
    }

    fun onDigitsEntered(value: Int) {
        digitsTyped = true
        mutableState.update { it.copy(digits = value.coerceIn(MIN_DIGITS, MAX_DIGITS), creation = AccountCreation.Idle) }

        val name = state.value.name
        val known = freeDigits?.takeIf { it.name == name && name.length >= MIN_USERNAME_LENGTH }
        if (known != null) {
            checkJob?.cancel()
            settle(on = known.digits)
        } else {
            check()
        }
    }

    /** Goes on with the name and number shown at the tap, once the check has said they are free. */
    fun onContinue() {
        val current = state.value
        if (!current.canContinue) return
        val shown = ShownName(current.name, current.digits)
        mutableState.update { it.copy(creation = AccountCreation.Running) }
        if (current.status != NameStatus.AVAILABLE && current.status != NameStatus.CHECKING) check()

        launch {
            checkJob?.join()
            if (isConfirmed(shown)) createAccount(shown)
        }
    }

    fun onWalletCreated() {
        val shown = awaitingWallet ?: return
        awaitingWallet = null
        mutableState.update { it.copy(creation = AccountCreation.Running) }
        launch {
            interactor.markAccountNew()
            claim(shown)
        }
    }

    fun onRecover() {
        router.openRecoverOptions()
    }

    fun onTermsClicked() {
        router.openTermsOfUse()
    }

    fun onPrivacyPolicyClicked() {
        router.openPrivacyPolicy()
    }

    fun onWalletRestored() {
        router.openClaimUsername(ClaimUsernamePayload.Restored)
    }

    private fun observeOnboardingStatus() {
        interactor.observeOnboardingStatus()
            .onEach(::moveOnWhenClaimed)
            .launchIn(this)
    }

    private fun moveOnWhenClaimed(status: AccountOnboardingStatus) {
        when {
            status.isOnboarded -> router.openMain()
            status.isWaitingInQueue -> router.openRegistrationQueue()
        }
    }

    /** Only with the name and number the person saw when they tapped: the check can move the number to a free one. */
    private fun isConfirmed(shown: ShownName): Boolean {
        val current = state.value
        val confirmed = current.status == NameStatus.AVAILABLE && current.name == shown.name && current.digits == shown.digits
        if (!confirmed) {
            val creation = if (current.status == NameStatus.FAILED) {
                AccountCreation.Stopped(NameHint.CHECK_FAILED_RETRY)
            } else {
                AccountCreation.Idle
            }
            mutableState.update { it.copy(creation = creation) }
        }
        return confirmed
    }

    // A wallet made on an earlier try stays, so a try after a failed claim claims again without a second one.
    private suspend fun createAccount(shown: ShownName) {
        if (interactor.hasAccount()) {
            claim(shown)
            return
        }
        // Back from the backup screens finds this screen as it was before Continue.
        mutableState.update { it.copy(creation = AccountCreation.Idle) }
        awaitingWallet = shown
        if (interactor.canCreatePasskeyWallet()) router.openCreateWallet() else router.openWriteDownPhrase()
    }

    // Claimed and queued names move on through the onboarding status, so the screen stays creating until then.
    private suspend fun claim(shown: ShownName) {
        when (val outcome = interactor.claim(shown.name, shown.digits.asDigitsText())) {
            ClaimUsernameOutcome.Claimed, ClaimUsernameOutcome.Queued -> Unit
            ClaimUsernameOutcome.PaymentRequired -> stopAndOpen(router::openClaimUnavailable)
            is ClaimUsernameOutcome.SuffixTaken -> moveToFreshNumber(shown.name, outcome.freshDigits)
            ClaimUsernameOutcome.Unavailable -> mutableState.update {
                it.copy(status = NameStatus.TAKEN, creation = AccountCreation.Idle)
            }
            is ClaimUsernameOutcome.Failed -> when (outcome.error) {
                UsernameFlowError.VerificationUnavailable -> stopAndOpen(router::openClaimUnavailable)
                UsernameFlowError.VerificationRejected -> stopAndOpen(router::openIntegrityFailed)
                else -> mutableState.update { it.copy(creation = AccountCreation.Stopped(NameHint.NOT_CREATED)) }
            }
        }
    }

    private fun stopAndOpen(screen: () -> Unit) {
        mutableState.update { it.copy(creation = AccountCreation.Idle) }
        screen()
    }

    private fun moveToFreshNumber(name: String, fresh: List<String>) {
        val free = fresh.mapNotNull(String::toIntOrNull)
        freeDigits = FreeDigits(name, free)
        digitsTyped = false
        val next = free.firstOrNull()
        mutableState.update {
            if (next == null) {
                it.copy(status = NameStatus.TAKEN, creation = AccountCreation.Idle)
            } else {
                it.copy(digits = next, status = NameStatus.AVAILABLE, creation = AccountCreation.Stopped(NameHint.NEW_NUMBER))
            }
        }
    }

    private fun land() {
        mutableState.update {
            it.copy(
                isGenerated = true,
                landings = it.landings + 1,
                suggestions = UsernameSuggestions.names(SUGGESTION_COUNT, excluding = it.name).toImmutableList()
            )
        }
        check()
    }

    /** A typed name is checked once the typing pauses, a generated one at once. A late answer about a name no longer shown is dropped. */
    private fun check() {
        checkJob?.cancel()
        val current = state.value
        if (current.name.length < MIN_USERNAME_LENGTH) {
            mutableState.update { it.copy(status = NameStatus.TOO_SHORT) }
            return
        }
        mutableState.update { it.copy(status = NameStatus.CHECKING) }

        val name = current.name
        val pause = if (current.isGenerated) Duration.ZERO else TYPED_NAME_PAUSE
        checkJob = launch {
            delay(pause)
            val answer = interactor.checkName(name)
            ensureActive()
            if (state.value.name == name) apply(answer, name)
        }
    }

    private fun apply(answer: Result<UsernameAvailabilityState>, name: String) {
        answer
            .onSuccess { availability ->
                when (availability) {
                    is UsernameAvailabilityState.Available -> {
                        val free = availability.availableDigits.mapNotNull(String::toIntOrNull)
                        freeDigits = FreeDigits(name, free)
                        settle(on = free)
                    }

                    UsernameAvailabilityState.Taken -> mutableState.update { it.copy(status = NameStatus.TAKEN) }
                    UsernameAvailabilityState.Invalid -> mutableState.update { it.copy(status = NameStatus.INVALID) }
                }
            }
            .onFailure { mutableState.update { it.copy(status = NameStatus.FAILED) } }
    }

    private fun settle(on: List<Int>) {
        val digits = state.value.digits
        val other = on.randomOrNull()
        mutableState.update {
            when {
                digits in on -> it.copy(status = NameStatus.AVAILABLE)
                !digitsTyped && other != null -> it.copy(digits = other, status = NameStatus.AVAILABLE)
                else -> it.copy(status = NameStatus.TAKEN)
            }
        }
    }

    private class FreeDigits(val name: String, val digits: List<Int>)

    private data class ShownName(val name: String, val digits: Int)
}

internal fun Int.asDigitsText(): String = toString().padStart(2, '0')
