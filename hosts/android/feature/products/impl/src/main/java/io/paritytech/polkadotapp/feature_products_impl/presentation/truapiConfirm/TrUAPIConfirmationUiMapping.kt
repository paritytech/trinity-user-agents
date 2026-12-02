package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import kotlinx.collections.immutable.toImmutableList
import java.text.DateFormat
import java.util.Date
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

    is TrUAPIConfirmation.Honour -> when (val action = action) {
        is TrUAPIConfirmation.Honour.Action.Vote -> build(
            RCommon.string.truapi_confirm_title_honour_vote,
            detail(RCommon.string.truapi_confirm_label_honour_subject, subject),
            detailRes(RCommon.string.truapi_confirm_label_honour_direction, action.direction.toRes()),
            *sheet.toDetails(action).toTypedArray(),
        )
        TrUAPIConfirmation.Honour.Action.Clear -> build(
            RCommon.string.truapi_confirm_title_honour_clear,
            detail(RCommon.string.truapi_confirm_label_honour_subject, subject),
            *sheet.toDetails(action).toTypedArray(),
        )
    }.copy(closeOnly = sheet is TrUAPIConfirmation.Honour.Sheet.Notice)
}

private fun TrUAPIConfirmation.Honour.Direction.toRes() = when (this) {
    TrUAPIConfirmation.Honour.Direction.UP -> RCommon.string.truapi_confirm_value_honour_up
    TrUAPIConfirmation.Honour.Direction.DOWN -> RCommon.string.truapi_confirm_value_honour_down
}

private fun TrUAPIConfirmation.Honour.Sheet.toDetails(action: TrUAPIConfirmation.Honour.Action): List<TrUAPIConfirmationDetail> = when (this) {
    is TrUAPIConfirmation.Honour.Sheet.Confirm -> when (val removed = removed) {
        null -> listOf(
            detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_new),
        )
        else -> listOf(
            detailRes(removed.label(action), removed.direction.toRes()),
            detail(RCommon.string.truapi_confirm_label_honour_replaced_at, formatEpochSeconds(removed.voteTime)),
        )
    }
    is TrUAPIConfirmation.Honour.Sheet.Notice -> listOf(
        when (val reason = reason) {
            TrUAPIConfirmation.Honour.Reason.AlreadyVoted ->
                detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_already)
            is TrUAPIConfirmation.Honour.Reason.ChangeTooSoon ->
                detail(RCommon.string.truapi_confirm_label_honour_change_from, formatEpochSeconds(reason.availableAt))
            is TrUAPIConfirmation.Honour.Reason.NoPointAvailable ->
                detail(RCommon.string.truapi_confirm_label_honour_vote_from, formatEpochSeconds(reason.availableAt))
            TrUAPIConfirmation.Honour.Reason.NotVoted ->
                detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_not_voted)
            is TrUAPIConfirmation.Honour.Reason.ClearTooSoon ->
                detail(RCommon.string.truapi_confirm_label_honour_clear_from, formatEpochSeconds(reason.availableAt))
            TrUAPIConfirmation.Honour.Reason.InProgress ->
                detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_in_progress)
            TrUAPIConfirmation.Honour.Reason.NotEligible ->
                detailRes(RCommon.string.truapi_confirm_label_honour_state, RCommon.string.truapi_confirm_value_honour_not_eligible)
        },
    )
}

private fun TrUAPIConfirmation.Honour.RemovedVote.label(action: TrUAPIConfirmation.Honour.Action) = when (this) {
    is TrUAPIConfirmation.Honour.RemovedVote.OtherSubject -> RCommon.string.truapi_confirm_label_honour_removes_other
    is TrUAPIConfirmation.Honour.RemovedVote.ThisSubject -> when (action) {
        is TrUAPIConfirmation.Honour.Action.Vote -> RCommon.string.truapi_confirm_label_honour_replaces
        TrUAPIConfirmation.Honour.Action.Clear -> RCommon.string.truapi_confirm_label_honour_clears
    }
}

private fun formatEpochSeconds(seconds: ULong): String =
    DateFormat.getDateTimeInstance().format(Date(seconds.toLong() * 1000))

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
