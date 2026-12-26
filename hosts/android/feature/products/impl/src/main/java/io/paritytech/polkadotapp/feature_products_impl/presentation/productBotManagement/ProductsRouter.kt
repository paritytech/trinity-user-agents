package io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement

import io.paritytech.polkadotapp.common.presentation.navigation.ReturnableRouter
import io.paritytech.polkadotapp.common.presentation.navigation.TabRouter
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_products_api.presentation.PocketAddCardPayload
import io.paritytech.polkadotapp.feature_products_api.presentation.SpaBrowserPayload
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingFrameRequest
import io.paritytech.polkadotapp.feature_products_impl.domain.funding.FundingIntentId
import uniffi.truapi.ProductId

interface ProductsRouter : ReturnableRouter, TabRouter {
    /** Returns whether the sheet is showing. Navigation is ignored while the app is not on screen. */
    suspend fun openSignTransaction(): Boolean

    /**
     * For the sheet to close itself, on the main thread. Does nothing unless the sheet is on top, so a pop
     * that came late cannot take another screen down.
     */
    fun closeSignTransaction()

    fun openSpaBrowser(payload: SpaBrowserPayload)

    /** Leave the browser for the main screen, which resumes on its last selected bottom tab. */
    fun leaveBrowser()
    fun openProductChat(productId: ProductId)
    fun openChat(chatId: ChatId)

    suspend fun openPermissionPrompt(requestId: String): Boolean
    suspend fun closePermissionPrompt(requestId: String?)
    suspend fun openPaymentRequestPrompt(): Boolean

    /** For the sheet to close itself, as [closeSignTransaction] is. */
    fun closePaymentRequestPrompt()
    suspend fun openTopUpRequestPrompt(): Boolean

    /** For the sheet to close itself, as [closeSignTransaction] is. */
    fun closeTopUpRequestPrompt()

    /**
     * Confirmation prompt for an action the TrUAPI Rust core is about to take. Returns whether the sheet is
     * showing, as [openSignTransaction] does.
     */
    suspend fun openTrUAPIConfirmation(): Boolean

    /** For the sheet to close itself, as [closeSignTransaction] is. */
    fun closeTrUAPIConfirmation()

    /**
     * The signing sheet for a confirmation the TrUAPI Rust core rendered in full. Returns whether the sheet is
     * showing, as [openSignTransaction] does.
     */
    suspend fun openContentConfirmation(): Boolean

    /** For the sheet to close itself, as [closeSignTransaction] is. */
    fun closeContentConfirmation()

    /** Picker for the one contact a product asked the user to name. */
    suspend fun openTrUAPIContactPick(): Boolean
    suspend fun closeTrUAPIContactPick()

    /** Viewfinder for the one code a product asked the user to scan. */
    suspend fun openTrUAPIProductScan(): Boolean
    suspend fun closeTrUAPIProductScan()

    suspend fun openFundingOverlay(intentId: FundingIntentId)

    // Also takes down its provider screen on top of it; anything else on top, and the sheet under it, stays.
    suspend fun closeFundingOverlay(intentId: FundingIntentId)

    suspend fun openFundingEnded(intentId: FundingIntentId)

    suspend fun closeFundingEnded(intentId: FundingIntentId)

    /** Every funding session, in flight and ended, over whatever is on screen. */
    suspend fun openFundingHistory()

    // Also while under its own provider screen.
    suspend fun isFundingOverlayShown(intentId: FundingIntentId): Boolean

    suspend fun openFundingProviderFrame(request: FundingFrameRequest)

    // Only when it is the screen on top.
    suspend fun closeFundingProviderFrame(intentId: FundingIntentId)

    fun openProductSettings(productId: ProductId)
    fun openProductPermissions(productId: ProductId)

    /** Approval sheet for a card the user was offered through a Pocket deeplink. */
    fun openPocketAddCard(payload: PocketAddCardPayload)
}
