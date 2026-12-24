package io.paritytech.polkadotapp.feature_usernames_impl.presentation.claim

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import io.paritytech.polkadotapp.common.presentation.ui.errors.NoConnectionPresentationError
import io.paritytech.polkadotapp.common.presentation.ui.errors.PresentationError
import io.paritytech.polkadotapp.common.presentation.ui.errors.ServerPresentationError
import io.paritytech.polkadotapp.common.presentation.ui.errors.StringResPresentationError
import io.paritytech.polkadotapp.feature_usernames_impl.domain.error.UsernameFlowError
import io.paritytech.polkadotapp.common.R as RCommon

fun UsernameFlowError.toPresentationError(): PresentationError = when (this) {
    UsernameFlowError.NoConnection -> NoConnectionPresentationError(this)

    UsernameFlowError.VerificationUnavailable -> VerificationUnavailablePresentationError

    UsernameFlowError.VerificationRejected ->
        StringResPresentationError(RCommon.string.username_error_verification_rejected)

    UsernameFlowError.VerificationBusy -> StringResPresentationError(RCommon.string.username_error_verification_busy)

    UsernameFlowError.Server -> ServerPresentationError(this)

    UsernameFlowError.Cancelled,
    UsernameFlowError.Unknown -> StringResPresentationError(RCommon.string.username_error_unknown)
}

private object VerificationUnavailablePresentationError : PresentationError {
    @Composable
    override fun message(): String = stringResource(
        RCommon.string.username_error_verification_unavailable,
        stringResource(RCommon.string.polkadot_downloads_address)
    )
}
