package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import kotlinx.collections.immutable.toImmutableList
import uniffi.truapi.HonourAction
import uniffi.truapi.HonourDirection
import uniffi.truapi.HonourNotice
import uniffi.truapi.HonourVoteRemoval
import uniffi.truapi.HonourSheet
import kotlin.time.Instant
import io.paritytech.polkadotapp.common.R as RCommon

/**
 * Renders each core review as a title plus typed detail rows. Exhaustive, so a
 * new confirmation variant cannot reach the user as an unlabelled prompt.
 * Signing is not here: it goes to the app's own signing sheet.
 */
fun TrUAPIConfirmation.Prompt.toUiState(): TrUAPIConfirmationUiState = when (this) {
    is TrUAPIConfirmation.StatementSign -> build(
        RCommon.string.truapi_confirm_title_statement_sign,
        detail(RCommon.string.truapi_confirm_label_payload_size, "$payloadSize"),
    )

    is TrUAPIConfirmation.AccountAlias -> build(
        RCommon.string.truapi_confirm_title_account_alias,
        detail(RCommon.string.truapi_confirm_label_context, proofContext.value),
        detail(RCommon.string.truapi_confirm_label_ring, ring),
    )

    is TrUAPIConfirmation.CreateProof -> build(
        RCommon.string.truapi_confirm_title_create_proof,
        detail(RCommon.string.truapi_confirm_label_context, proofContext.value),
        detail(RCommon.string.truapi_confirm_label_ring, ring),
        detail(RCommon.string.truapi_confirm_label_message_size, "$messageSize"),
    )

    is TrUAPIConfirmation.IdentityDisclosure -> build(
        RCommon.string.truapi_confirm_title_identity_disclosure,
    )

    is TrUAPIConfirmation.ResourceAllocation -> build(
        RCommon.string.truapi_confirm_title_resource_allocation,
        *resources.map { detail(RCommon.string.truapi_confirm_label_resource, it) }.toTypedArray(),
    )

    is TrUAPIConfirmation.AccountAccess -> build(
        RCommon.string.truapi_confirm_title_account_access,
        detail(RCommon.string.truapi_confirm_label_target_product, targetProductId.value),
    )

    is TrUAPIConfirmation.ProductSubtree -> build(
        RCommon.string.truapi_confirm_title_product_subtree,
    )

    is TrUAPIConfirmation.NftPurseDrain -> build(
        RCommon.string.truapi_confirm_title_nft_purse_drain,
        detail(RCommon.string.truapi_confirm_label_nft_from_purse, "$fromPurse"),
        ownerProductId?.let { detail(RCommon.string.truapi_confirm_label_nft_owner, it.value) }
            ?: detailRes(RCommon.string.truapi_confirm_label_nft_owner, RCommon.string.truapi_confirm_value_nft_owner_you),
        detail(RCommon.string.truapi_confirm_label_nft_item_count, "$itemCount"),
        destination.toDetail(),
    )

    is TrUAPIConfirmation.StatementSlotReplacement -> build(
        RCommon.string.truapi_confirm_title_statement_slot_replacement,
        holder.toDetail(),
        detailRes(
            RCommon.string.truapi_confirm_label_slot_effect,
            RCommon.string.truapi_confirm_value_slot_effect,
        ),
    )

    is TrUAPIConfirmation.Honour -> when (val action = action) {
        is HonourAction.Vote -> build(
            RCommon.string.truapi_confirm_title_honour_vote,
            detail(RCommon.string.truapi_confirm_label_honour_subject, subject),
            detailRes(RCommon.string.truapi_confirm_label_honour_direction, action.v1.toRes()),
            *sheet.toDetails(action).toTypedArray(),
        )
        HonourAction.Clear -> build(
            RCommon.string.truapi_confirm_title_honour_clear,
            detail(RCommon.string.truapi_confirm_label_honour_subject, subject),
            *sheet.toDetails(action).toTypedArray(),
        )
    }.copy(closeOnly = sheet is HonourSheet.Notice)
}

private fun TrUAPIConfirmation.StatementSlotReplacement.Holder.toDetail() = when (this) {
    is TrUAPIConfirmation.StatementSlotReplacement.Holder.Product ->
        detail(RCommon.string.truapi_confirm_label_slot_holder, productId.value)
    TrUAPIConfirmation.StatementSlotReplacement.Holder.Wallet ->
        detailRes(RCommon.string.truapi_confirm_label_slot_holder, RCommon.string.truapi_confirm_value_slot_holder_wallet)
    is TrUAPIConfirmation.StatementSlotReplacement.Holder.TrackedAccount ->
        detail(RCommon.string.truapi_confirm_label_slot_holder, label)
    TrUAPIConfirmation.StatementSlotReplacement.Holder.Unknown ->
        detailRes(RCommon.string.truapi_confirm_label_slot_holder, RCommon.string.truapi_confirm_value_slot_holder_unknown)
}

private fun HonourDirection.toRes() = when (this) {
    HonourDirection.UP -> RCommon.string.truapi_confirm_value_honour_up
    HonourDirection.DOWN -> RCommon.string.truapi_confirm_value_honour_down
}

private fun HonourSheet.toDetails(action: HonourAction): List<TrUAPIConfirmationDetail> = when (this) {
    is HonourSheet.Confirm -> when (val removal = removal) {
        null -> listOf(
            detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_new),
        )
        is HonourVoteRemoval.SameSubject -> buildRemovalDetails(
            labelRes = when (action) {
                is HonourAction.Vote -> RCommon.string.truapi_confirm_label_honour_replaces
                HonourAction.Clear -> RCommon.string.truapi_confirm_label_honour_clears
            },
            direction = removal.direction,
            voteTime = removal.voteTime,
        )
        is HonourVoteRemoval.OtherSubject -> buildRemovalDetails(
            labelRes = RCommon.string.truapi_confirm_label_honour_removes_other,
            direction = removal.direction,
            voteTime = removal.voteTime,
        )
    }
    is HonourSheet.Notice -> listOf(
        when (val reason = reason) {
            HonourNotice.AlreadyVoted ->
                detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_already)
            is HonourNotice.ChangeTooSoon ->
                buildTimeDetail(RCommon.string.truapi_confirm_label_honour_change_from, reason.availableAt)
            is HonourNotice.NoPointAvailable ->
                buildTimeDetail(RCommon.string.truapi_confirm_label_honour_vote_from, reason.availableAt)
            HonourNotice.NotVoted ->
                detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_not_voted)
            is HonourNotice.ClearTooSoon ->
                buildTimeDetail(RCommon.string.truapi_confirm_label_honour_clear_from, reason.availableAt)
            HonourNotice.InProgress ->
                detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_in_progress)
            HonourNotice.NotEligible ->
                detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_not_eligible)
        },
    )
}

private fun buildRemovalDetails(labelRes: Int, direction: HonourDirection, voteTime: ULong) = listOf(
    detailRes(labelRes, direction.toRes()),
    buildTimeDetail(RCommon.string.truapi_confirm_label_honour_vote_time, voteTime),
)

private fun buildTimeDetail(labelRes: Int, epochSeconds: ULong) =
    TrUAPIConfirmationDetail(labelRes, DetailValue.DateTime(Instant.fromEpochSeconds(epochSeconds.toLong())))

private fun TrUAPIConfirmation.NftPurseDrain.Destination.toDetail() = when (this) {
    is TrUAPIConfirmation.NftPurseDrain.Destination.Purse ->
        detail(RCommon.string.truapi_confirm_label_nft_to_purse, "$purse")
    is TrUAPIConfirmation.NftPurseDrain.Destination.ExternalKey ->
        detail(RCommon.string.truapi_confirm_label_nft_to_key, keyHex)
    TrUAPIConfirmation.NftPurseDrain.Destination.Cheque ->
        detailRes(RCommon.string.truapi_confirm_label_nft_to, RCommon.string.truapi_confirm_value_nft_cheque)
    TrUAPIConfirmation.NftPurseDrain.Destination.Refund ->
        detailRes(RCommon.string.truapi_confirm_label_nft_to, RCommon.string.truapi_confirm_value_nft_refund)
}

private fun TrUAPIConfirmation.Prompt.build(
    titleRes: Int,
    vararg details: TrUAPIConfirmationDetail,
) = TrUAPIConfirmationUiState(
    titleRes = titleRes,
    productId = requesterProductId,
    details = details.toList().toImmutableList(),
    closeOnly = false,
)

private fun detail(labelRes: Int, value: String) =
    TrUAPIConfirmationDetail(labelRes, DetailValue.Text(value))

private fun detailRes(labelRes: Int, valueRes: Int) =
    TrUAPIConfirmationDetail(labelRes, DetailValue.Resource(valueRes))
