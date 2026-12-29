//! The call of the view function that gives the free unload tokens of a period.
//!
//! The runtime takes the arguments of a view function as one byte vector, and returns the
//! encoded value inside a `Result`. subxt's own `view_functions().call` leaves out both,
//! so the runtime stops with an error. The call is therefore encoded and decoded here.

use anyhow::{Context, anyhow};
use parity_scale_codec::{Decode, DecodeAll, Encode};
use subxt::{client::OnlineClientAtBlock, config::SubstrateConfig};

use super::{FREE_TOKEN_INFO, FreeTokenLimits, PALLET};

/// The free unload tokens of one period at the block of `client`.
pub async fn read_free_token_limits(
	client: &OnlineClientAtBlock<SubstrateConfig>,
) -> anyhow::Result<FreeTokenLimits> {
	let pallet = client.metadata_ref().pallet_by_name(PALLET);
	let function = pallet.and_then(|pallet| pallet.view_function_by_name(FREE_TOKEN_INFO));
	let function =
		function.with_context(|| format!("no view function {PALLET}::{FREE_TOKEN_INFO}"))?;
	let no_arguments: Vec<u8> = Vec::new();
	let call = (function.query_id(), no_arguments).encode();
	let answer = client.view_functions().call_raw(Some(&call)).await?;
	decode_limits(&answer)
}

/// The limits in `answer`, the runtime's result of the call.
fn decode_limits(answer: &[u8]) -> anyhow::Result<FreeTokenLimits> {
	let result = Result::<Vec<u8>, ()>::decode(&mut &*answer)
		.with_context(|| format!("the answer is no result: {answer:?}"))?;
	let value = result.map_err(|()| anyhow!("the runtime refused the call: {answer:?}"))?;
	let (people, lite_people) = <(u32, u32)>::decode_all(&mut value.as_slice())
		.with_context(|| format!("two numbers expected, got {value:?}"))?;
	Ok(FreeTokenLimits { people, lite_people })
}
