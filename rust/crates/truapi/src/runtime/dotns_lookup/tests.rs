use std::sync::{Arc, Mutex};

use futures::executor::block_on;
use serde_json::Value;

use super::*;
use crate::{
	Spawner,
	test_support::{ScriptedProvider, asset_hub_frames, sent_count, view_output},
};

/// The scripted Asset Hub, with each storage value and view answer echoing
/// what was asked. Views are answered only once `together` of them started.
fn asset_hub(together: usize) -> (Arc<ScriptedProvider>, ChainRuntime) {
	let held = Mutex::new(Vec::new());
	let provider = Arc::new(ScriptedProvider::with_frames(move |request| {
		let frames = asset_hub_frames(
			request,
			|key| Some(key.to_vec()),
			|_, input| view_output(input.to_vec(), false),
		);
		let parsed: Value = serde_json::from_str(request).unwrap();
		if parsed["method"] != "chainHead_v1_call" {
			return frames;
		}
		let mut held = held.lock().unwrap();
		held.push(frames);
		if held.len() < together { Vec::new() } else { held.drain(..).flatten().collect() }
	}));
	let chain = ChainRuntime::new(provider.clone(), Spawner::for_test());
	(provider, chain)
}

/// Every read of a lookup lands on the one best block the follow reports,
/// which the scripted node checks, its views start together, and nothing it
/// sends is a legacy method.
#[test]
fn a_lookup_reads_one_best_block_on_the_follow() {
	let (provider, chain) = asset_hub(3);
	let read = DotnsLookup::at_best_block(&chain, [0x11; 32], |mut lookup| async move {
		let value = lookup.storage(vec![0xab]).await?;
		let views = lookup.views(&[0x44; 20], (0..3).map(|index| vec![index]).collect()).await;
		Ok::<_, DotnsError>((value, views.into_iter().map(Result::unwrap).collect::<Vec<_>>()))
	});
	assert_eq!(block_on(read).unwrap(), (Some(vec![0xab]), vec![vec![0], vec![1], vec![2]]));
	assert_eq!(sent_count(&provider, "chainHead_v1_call"), 3);
	let sent = provider.sent.lock().unwrap();
	assert!(sent.iter().all(|request| request.contains("\"chainHead_v1_")), "{sent:?}");
}

/// A burst of lookups for different names, more than a node's follow budget,
/// all resolve on one follow.
#[test]
fn a_burst_of_different_names_all_resolve() {
	let (provider, chain) = asset_hub(1);
	let outcomes = block_on(futures::future::join_all((0u8..8).map(|name| {
		DotnsLookup::at_best_block(&chain, [0x11; 32], move |mut lookup| async move {
			let record = lookup.storage(vec![name]).await?;
			let view = lookup.view(&[0x44; 20], vec![name]).await.unwrap();
			Ok::<_, DotnsError>((record, view))
		})
	})));
	let outcomes: Vec<_> = outcomes.into_iter().map(Result::unwrap).collect();
	assert_eq!(outcomes, (0u8..8).map(|name| (Some(vec![name]), vec![name])).collect::<Vec<_>>());
	assert_eq!(sent_count(&provider, "chainHead_v1_follow"), 1);
}

/// A node whose follow reports no block fails the lookup in one step instead
/// of holding its caller.
#[test]
fn a_lookup_with_no_best_block_fails_in_one_step() {
	let provider = Arc::new(ScriptedProvider::with_frames(|_| Vec::new()));
	let chain = ChainRuntime::new(provider, Spawner::for_test());
	let lookup = DotnsLookup::at_best_block(&chain, [0x11; 32], |_| async { Ok::<_, DotnsError>(()) });
	let failed = block_on(lookup).expect_err("no best block, no lookup");
	assert_eq!(failed.to_string(), "finding the best Asset Hub block timed out");
}
