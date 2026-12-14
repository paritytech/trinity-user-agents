package io.paritytech.polkadotapp.feature_backup_impl.presentation.error

import io.paritytech.polkadotapp.common.presentation.ui.errors.PresentationError
import io.paritytech.polkadotapp.common.presentation.ui.errors.PresentationThrowable
import io.paritytech.polkadotapp.common.presentation.ui.errors.StringResPresentationError
import io.paritytech.polkadotapp.common.R as RCommon

class WrongMnemonicPresentationError :
    PresentationThrowable(null),
    PresentationError by StringResPresentationError(RCommon.string.backup_error_wrong_mnemonic)
