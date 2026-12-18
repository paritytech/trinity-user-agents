package io.paritytech.polkadotapp.app.root.navigation.backup

import android.content.Context
import android.content.Intent
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.app.R
import io.paritytech.polkadotapp.app.root.navigation.BaseNavigator
import io.paritytech.polkadotapp.app.root.navigation.NavigationHolder
import io.paritytech.polkadotapp.common.utils.openChrome
import io.paritytech.polkadotapp.common.utils.screenLockSettingsIntent
import io.paritytech.polkadotapp.feature_backup_api.mnemonic.model.ConfirmMnemonicPayload
import io.paritytech.polkadotapp.feature_backup_api.presentation.CreateWalletPayload
import io.paritytech.polkadotapp.feature_backup_impl.BackupRouter
import io.paritytech.polkadotapp.feature_backup_impl.mnemonic.confirm.ConfirmMnemonicFragment
import javax.inject.Inject

class BackupNavigator @Inject constructor(
    navigationHolder: NavigationHolder,
    @param:ApplicationContext
    private val context: Context
) : BaseNavigator(navigationHolder), BackupRouter {
    override fun openRecoverMnemonic() {
        performNavigation(R.id.action_recover_options_to_recoverMnemonicFragment)
    }

    override fun openWriteDownPhrase() {
        performNavigation(R.id.action_create_wallet_to_writeDownPhraseFragment)
    }

    override fun openScreenLockSettings() {
        startSystemScreen(screenLockSettingsIntent())
    }

    override fun openChrome() {
        context.openChrome()
    }

    override fun openConfirmMnemonic(payload: ConfirmMnemonicPayload) {
        performNavigation(
            actionId = R.id.action_write_down_phrase_to_confirmMnemonicFragment,
            args = ConfirmMnemonicFragment.createBundle(payload),
        )
    }

    override fun returnToBackupStatus() {
        popBackstack(R.id.BackupStatusFragment)
    }

    override fun returnCreatedWallet() {
        val claimingScreen = if (isOnBackStack(R.id.minimalOnboardingFragment)) {
            R.id.minimalOnboardingFragment
        } else {
            R.id.claimUsernameFragment
        }
        backToWithResult(claimingScreen, CreateWalletPayload.REQUEST_KEY, CreateWalletPayload.Result.CREATED)
    }

    private fun startSystemScreen(intent: Intent) {
        context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}
