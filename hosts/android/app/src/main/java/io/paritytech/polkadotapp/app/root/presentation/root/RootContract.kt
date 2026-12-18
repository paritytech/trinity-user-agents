package io.paritytech.polkadotapp.app.root.presentation.root

import androidx.compose.ui.unit.Dp
import io.paritytech.polkadotapp.common.presentation.tabs.BottomTab
import io.paritytech.polkadotapp.feature_app_update_api.domain.model.AppUpdatePrompt
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatOverlay
import io.paritytech.polkadotapp.feature_connection_status_api.presentation.mixin.ChainHealthIndicatorsModel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow
import uniffi.truapi.StackNotice

interface RootContract {
    val showDevResetPrompt: StateFlow<Boolean>

    val chatOverlays: Flow<List<ChatOverlay>>
    val isOnboarded: Flow<Boolean>
    val bottomNavHeight: StateFlow<Dp>
    val chainsHealth: StateFlow<ChainHealthIndicatorsModel>
    val isNetworkStatusTooltipVisible: StateFlow<Boolean>
    val isPaymentsSetupNoticeVisible: StateFlow<Boolean>
    val stackNotice: StateFlow<StackNotice?>
    val currentTab: StateFlow<BottomTab>
    val appUpdatePrompt: StateFlow<AppUpdatePrompt>

    fun onDevResetStartOverClick()

    fun onDevResetDismissClick()

    fun dismissNetworkStatusTooltip()

    fun dismissPaymentsSetupNotice()

    fun closeStackNotice(notice: StackNotice)

    fun onAppUpdateLaterClick()
}
