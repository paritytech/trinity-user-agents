use futures::executor::block_on;
use schnorrkel::{ExpansionMode, MiniSecretKey};
use serde_json::json;

use super::*;
use crate::host_logic::{
	product_account::SR25519_SIGNING_CONTEXT, statement_store::decode_verified_statement_data,
};

fn key() -> schnorrkel::Keypair {
	MiniSecretKey::from_bytes(&[7; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519)
}

fn statement(channel: Option<[u8; 32]>) -> HostStatement {
	HostStatement::prepare(latest::Statement {
		proof: None,
		decryption_key: None,
		expiry: statement_v2_expiry(1_763_164_802, None),
		channel,
		topics: vec![[4; 32]],
		data: Some(b"AB".to_vec()),
	})
	.unwrap()
}

#[test]
fn host_v2_statement_preserves_exact_signed_fields_and_scale_framing() {
	let key = key();
	let signer = key.public.to_bytes();
	for (channel, count, payload) in [
		(
			None,
			0x10,
			"020200000092d0176904040404040404040404040404040404040404040404040404040404040404040408084142",
		),
		(
			Some([3; 32]),
			0x14,
			"020200000092d0176903030303030303030303030303030303030303030303030303030303030303030304040404040404040404040404040404040404040404040404040404040404040408084142",
		),
	] {
		let statement = statement(channel);
		let bytes = block_on(statement.sign(signer, async |fields| {
			assert_eq!(hex::encode(fields), payload);
			Ok(key.sign_simple(SR25519_SIGNING_CONTEXT, fields).to_bytes())
		}))
		.unwrap();
		assert_eq!(&bytes[..3], &[count, 0, 0]);
		assert_eq!(hex::encode(&bytes[99..]), payload);
		let decoded = decode_verified_statement_data(&bytes, Some(signer)).unwrap();
		assert_eq!(
			(decoded.data.as_slice(), decoded.expiry),
			(b"AB".as_slice(), Some(0x6917d092_00000002))
		);
	}
}

#[test]
fn wrong_signer_and_tampering_do_not_reach_submission() {
	let key = key();
	let statement = statement(None);
	let sign =
		async |payload: &[u8]| Ok(key.sign_simple(SR25519_SIGNING_CONTEXT, payload).to_bytes());
	let wrong = MiniSecretKey::from_bytes(&[8; 32])
		.unwrap()
		.expand_to_keypair(ExpansionMode::Ed25519);
	assert!(matches!(
		block_on(statement.sign(wrong.public.to_bytes(), sign)),
		Err(HostStatementError::Invalid(_))
	));
	let mut signed = block_on(statement.sign(key.public.to_bytes(), sign)).unwrap();
	*signed.last_mut().unwrap() ^= 1;
	assert!(matches!(
		block_on(submit_host_statement(&signed, async |_, _| panic!("not sent"))),
		Err(HostStatementError::Invalid(_))
	));
}

#[test]
fn submit_preserves_store_verdicts_and_does_not_call_a_failure_success() {
	let key = key();
	let signed = block_on(statement(None).sign(key.public.to_bytes(), async |payload| {
		Ok(key.sign_simple(SR25519_SIGNING_CONTEXT, payload).to_bytes())
	}))
	.unwrap();
	let no_allowance = json!({"status":"rejected","reason":"noAllowance"});
	let outcome = block_on(submit_host_statement(&signed, async |method, params| {
		assert_eq!(method, "statement_submit");
		assert_eq!(hex::decode(params[0].strip_prefix("0x").unwrap()).unwrap(), signed);
		Ok(no_allowance.clone())
	}))
	.unwrap();
	assert_eq!(outcome, HostStatementSubmitOutcome::Rejected { response: no_allowance });
	for (reply, verdict) in [
		(json!({"status":"known"}), HostStatementSubmitOutcome::Known),
		(json!({"status":"knownExpired"}), HostStatementSubmitOutcome::KnownExpired),
	] {
		assert_eq!(
			block_on(submit_host_statement(&signed, async |_, _| Ok(reply))).unwrap(),
			verdict
		);
	}
	assert!(
		matches!(block_on(submit_host_statement(&signed, async |_, _| Err("disconnected".into()))), Err(HostStatementError::Transport(reason)) if reason == "disconnected")
	);
	assert!(matches!(
		block_on(submit_host_statement(&signed, async |_, _| Ok(Value::Null))),
		Err(HostStatementError::MalformedResult)
	));
}
