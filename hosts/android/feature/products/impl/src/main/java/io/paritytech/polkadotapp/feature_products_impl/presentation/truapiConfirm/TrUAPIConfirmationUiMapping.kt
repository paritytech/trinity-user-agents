package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import kotlinx.collections.immutable.toImmutableList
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

    is TrUAPIConfirmation.ChatAuthority -> build(
        RCommon.string.truapi_confirm_title_chat_authority,
    )

    is TrUAPIConfirmation.ProfileDisclosure -> build(
        RCommon.string.truapi_confirm_title_profile_disclosure,
    )

    is TrUAPIConfirmation.ResourceAllocation -> build(
        RCommon.string.truapi_confirm_title_resource_allocation,
        *resources.map { detail(RCommon.string.truapi_confirm_label_resource, it) }.toTypedArray(),
    )

    is TrUAPIConfirmation.PreimageSubmit -> build(
        RCommon.string.truapi_confirm_title_preimage_submit,
        detail(RCommon.string.truapi_confirm_label_payload_size, "$sizeBytes"),
        detail(RCommon.string.truapi_confirm_label_root_account, rootPublicKey),
        detail(RCommon.string.truapi_confirm_label_bulletin_network, genesisHash),
        TrUAPIConfirmationDetail(
            RCommon.string.truapi_confirm_label_automatic_uploads,
            DetailValue.FormattedResource(
                RCommon.string.truapi_confirm_automatic_upload_policy,
                listOf(automaticMaxBytes.toString(), automaticMaxUploads.toString(), automaticWindowSeconds.toString()),
            ),
        ),
    )

    is TrUAPIConfirmation.MainPurseChatPayment -> build(
        RCommon.string.truapi_confirm_title_main_purse_payment,
        detail(RCommon.string.truapi_confirm_label_recipient, recipient),
        detail(RCommon.string.truapi_confirm_label_amount_cents, amountCents.toString()),
        detail(RCommon.string.truapi_confirm_label_max_debit_cents, maxDebitCents.toString()),
        detail(RCommon.string.truapi_confirm_label_chain, genesisHash),
        detail(RCommon.string.truapi_confirm_label_asset_instance, coinageInstanceId?.toString() ?: "legacy"),
        detail(RCommon.string.truapi_confirm_label_payment_operation, operationId),
    )

    is TrUAPIConfirmation.AccountAccess -> build(
        RCommon.string.truapi_confirm_title_account_access,
        detail(RCommon.string.truapi_confirm_label_target_product, targetProductId.value),
    )

    is TrUAPIConfirmation.ProductSubtree -> build(
        RCommon.string.truapi_confirm_title_product_subtree,
    )
    is TrUAPIConfirmation.Calling -> build(
        RCommon.string.truapi_confirm_title_calling,
    )

    is TrUAPIConfirmation.NftPurseDrain -> build(
        RCommon.string.truapi_confirm_title_nft_purse_drain,
        detail(RCommon.string.truapi_confirm_label_nft_from_purse, "$fromPurse"),
        ownerProductId?.let { detail(RCommon.string.truapi_confirm_label_nft_owner, it.value) }
            ?: detailRes(RCommon.string.truapi_confirm_label_nft_owner, RCommon.string.truapi_confirm_value_nft_owner_you),
        detail(RCommon.string.truapi_confirm_label_nft_item_count, "$itemCount"),
        destination.toDetail(),
    )
}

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
    allowsAutomaticUploads = this is TrUAPIConfirmation.PreimageSubmit,
)

private fun detail(labelRes: Int, value: String) =
    TrUAPIConfirmationDetail(labelRes, DetailValue.Text(value))

private fun detailRes(labelRes: Int, valueRes: Int) =
    TrUAPIConfirmationDetail(labelRes, DetailValue.Resource(valueRes))
