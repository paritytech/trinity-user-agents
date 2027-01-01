package io.paritytech.polkadotapp.app.root.navigation.products

import androidx.core.os.bundleOf
import androidx.navigation.NavGraph
import io.paritytech.polkadotapp.app.R
import io.paritytech.polkadotapp.app.root.navigation.BaseNavigator
import io.paritytech.polkadotapp.app.root.navigation.NavigationHolder
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.toPayloadBundle
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.presentation.model.ChatFeedPayload
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_api.presentation.PocketAddCardPayload
import io.paritytech.polkadotapp.feature_products_api.presentation.ProductSettingsPayload
import io.paritytech.polkadotapp.feature_products_api.presentation.SpaBrowserPayload
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingFrameRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingIntentId
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.FundingBottomSheet
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.ended.FundingEndedBottomSheet
import io.paritytech.polkadotapp.feature_products_impl.presentation.funding.frame.FundingProviderFrameBottomSheet
import io.paritytech.polkadotapp.feature_products_impl.presentation.permissionPrompt.PermissionPromptBottomSheet
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.withContext
import uniffi.truapi.ProductId
import javax.inject.Inject

class ProductsNavigator @Inject constructor(
    private val navigationHolder: NavigationHolder,
    private val dispatchers: CoroutineDispatchers,
) : BaseNavigator(navigationHolder), ProductsRouter {
    override suspend fun openSignTransaction() =
        openSheet(R.id.action_global_to_transactionSignBottomSheet, R.id.transactionSignBottomSheet)

    override fun closeSignTransaction() = closeIfShowing(R.id.transactionSignBottomSheet)

    override fun openSpaBrowser(payload: SpaBrowserPayload) = performNavigation(
        actionId = R.id.action_global_to_spaBrowserFragment,
        args = payload.toPayloadBundle(SpaBrowserPayload::class.java.name),
    )

    override fun leaveBrowser() {
        back()
    }

    override fun openProductChat(productId: ProductId) {
        performNavigation(
            actionId = R.id.action_global_to_chatFeedFragment,
            args = ChatFeedPayload.botChat(productId.toChatExtensionId()).toPayloadBundle(),
        )
    }

    override fun openChat(chatId: ChatId) {
        performNavigation(
            actionId = R.id.action_global_to_chatFeedFragment,
            args = ChatFeedPayload.existingChat(chatId).toPayloadBundle(),
        )
    }

    override fun openProductSettings(productId: ProductId) {
        performNavigation(
            actionId = R.id.action_productList_to_productSettings,
            args = ProductSettingsPayload(productId = productId).toPayloadBundle()
        )
    }

    override fun openProductPermissions(productId: ProductId) {
        performNavigation(
            actionId = R.id.action_productSettings_to_permissionSettings,
            args = ProductSettingsPayload(productId = productId).toPayloadBundle()
        )
    }

    override suspend fun openPermissionPrompt(requestId: String) = withContext(dispatchers.main) {
        tryPerformNavigation(
            R.id.action_global_to_permissionPromptBottomSheet,
            bundleOf(PermissionPromptBottomSheet.REQUEST_ID to requestId),
        )
    }

    override suspend fun closePermissionPrompt(requestId: String?) = withContext(dispatchers.main) {
        val controller = navigationHolder.navController
        val entry = controller?.currentBackStackEntry
        if (entry?.destination?.id == R.id.permissionPromptBottomSheet &&
            entry.arguments?.getString(PermissionPromptBottomSheet.REQUEST_ID) == requestId
        ) {
            controller.popBackStack()
        }
    }

    override suspend fun openPaymentRequestPrompt() =
        openSheet(R.id.action_global_to_paymentRequestBottomSheet, R.id.paymentRequestBottomSheet)

    override fun closePaymentRequestPrompt() = closeIfShowing(R.id.paymentRequestBottomSheet)

    override suspend fun openTopUpRequestPrompt() = withContext(dispatchers.main) {
        tryPerformNavigation(R.id.action_global_to_topUpRequestBottomSheet)
    }

    override fun closeTopUpRequestPrompt() = closeIfShowing(R.id.topUpRequestBottomSheet)

    override suspend fun openTrUAPIConfirmation() =
        openSheet(R.id.action_global_to_truapiConfirmationBottomSheet, R.id.truapiConfirmationBottomSheet)

    override fun closeTrUAPIConfirmation() = closeIfShowing(R.id.truapiConfirmationBottomSheet)

    override suspend fun openContentConfirmation() =
        openSheet(R.id.action_global_to_contentConfirmationBottomSheet, R.id.contentConfirmationBottomSheet)

    override fun closeContentConfirmation() = closeIfShowing(R.id.contentConfirmationBottomSheet)

    override suspend fun openTrUAPIContactPick() = withContext(dispatchers.main) {
        tryPerformNavigation(R.id.action_global_to_truapiContactPickBottomSheet)
    }

    override suspend fun openFundingOverlay(intentId: FundingIntentId) = withContext(dispatchers.main) {
        performNavigation(
            R.id.action_global_to_fundingBottomSheet,
            bundleOf(FundingBottomSheet.SESSION_ID to intentId.value),
        )
    }

    override suspend fun closeFundingOverlay(intentId: FundingIntentId) = withContext(dispatchers.main) {
        popSession(R.id.fundingBottomSheet, FundingBottomSheet.SESSION_ID, intentId)
    }

    override suspend fun openFundingEnded(intentId: FundingIntentId) = withContext(dispatchers.main) {
        performNavigation(
            R.id.action_global_to_fundingEndedBottomSheet,
            bundleOf(FundingEndedBottomSheet.SESSION_ID to intentId.value),
        )
    }

    override suspend fun closeFundingEnded(intentId: FundingIntentId) = withContext(dispatchers.main) {
        popIfOnTop(R.id.fundingEndedBottomSheet, FundingEndedBottomSheet.SESSION_ID, intentId.value)
    }

    override suspend fun openFundingHistory() = withContext(dispatchers.main) {
        performNavigation(R.id.action_global_to_fundingHistoryBottomSheet)
    }

    override suspend fun isFundingOverlayShown(intentId: FundingIntentId): Boolean = withContext(dispatchers.main) {
        sessionOnTop(R.id.fundingBottomSheet, FundingBottomSheet.SESSION_ID, intentId)
    }

    override suspend fun openFundingProviderFrame(request: FundingFrameRequest) = withContext(dispatchers.main) {
        performNavigation(
            R.id.action_global_to_fundingProviderFrameBottomSheet,
            bundleOf(
                FundingProviderFrameBottomSheet.SESSION_ID to request.intentId.value,
                FundingProviderFrameBottomSheet.REQUEST_ID to request.id.value,
            ),
        )
    }

    override suspend fun closeFundingProviderFrame(intentId: FundingIntentId) = withContext(dispatchers.main) {
        popIfOnTop(R.id.fundingProviderFrameBottomSheet, FundingProviderFrameBottomSheet.SESSION_ID, intentId.value)
    }

    // The session's provider frame on top goes too; anything else on top, and the sheet under it, stays.
    private fun popSession(destinationId: Int, argument: String, intentId: FundingIntentId) {
        if (sessionOnTop(destinationId, argument, intentId)) navigationHolder.navController?.popBackStack(destinationId, inclusive = true)
    }

    private fun sessionOnTop(destinationId: Int, argument: String, intentId: FundingIntentId): Boolean {
        val stack = navigationHolder.navController?.currentBackStack?.value.orEmpty()
        val index = stack.indexOfLast { it.destination.id == destinationId && it.arguments?.getString(argument) == intentId.value }
        if (index < 0) return false

        val above = stack.drop(index + 1).filter { it.destination !is NavGraph }
        return above.all { it.arguments?.getString(FundingProviderFrameBottomSheet.SESSION_ID) == intentId.value }
    }

    private fun popIfOnTop(destinationId: Int, argument: String, value: String) {
        val controller = navigationHolder.navController
        val entry = controller?.currentBackStackEntry
        if (entry?.destination?.id == destinationId && entry.arguments?.getString(argument) == value) {
            controller.popBackStack()
        }
    }

    override suspend fun closeTrUAPIContactPick() = withContext(dispatchers.main) {
        closeIfShowing(R.id.truapiContactPickBottomSheet)
    }

    override suspend fun openTrUAPIProductScan() = withContext(dispatchers.main) {
        tryPerformNavigation(R.id.action_global_to_truapiProductScanBottomSheet)
    }

    override suspend fun closeTrUAPIProductScan() = withContext(dispatchers.main) {
        closeIfShowing(R.id.truapiProductScanBottomSheet)
    }

    /**
     * Returns whether the sheet opened. Navigation does nothing, without an error, while the app is off screen:
     * the fragment manager has saved its state, or no activity is attached.
     */
    private suspend fun openSheet(actionId: Int, destinationId: Int) = withContext(dispatchers.main) {
        performNavigation(actionId)
        isCurrentDestination(destinationId)
    }

    /**
     * Closes the prompt only when it is on top, so a sheet over it stays. A prompt under another
     * sheet closes itself when it is shown again, because its answer is already given.
     */
    private fun closeIfShowing(destinationId: Int) {
        // Not back(): that finishes the activity when the pop is refused, as it is while the app is off screen.
        if (isCurrentDestination(destinationId)) navigationHolder.navController?.popBackStack()
    }

    override fun openPocketAddCard(payload: PocketAddCardPayload) = performNavigation(
        actionId = R.id.action_global_to_pocketAddCardBottomSheet,
        args = payload.toPayloadBundle(),
    )
}
