//! Stack records held in memory, for tests that make their store fail.

use std::{
	collections::HashMap,
	sync::{
		Arc, Mutex,
		atomic::{AtomicBool, Ordering},
	},
};

use truapi::latest::GenericError;

use crate::stack::{ReplaceCheck, StackRecords};

/// Stack records held in memory, by stack id, in a store a test can break.
#[derive(Default)]
pub struct MemoryStackRecords {
	/// The record held for each stack id.
	pub records: Mutex<HashMap<String, Vec<u8>>>,
	/// Whether a write fails, as a full disk makes it.
	pub disk_full: AtomicBool,
	/// Whether a write never finishes.
	pub stuck: AtomicBool,
	/// Whether a read never finishes.
	pub read_stuck: AtomicBool,
	/// Whether a read fails, as a corrupt database makes it.
	pub read_fails: AtomicBool,
}

impl MemoryStackRecords {
	/// A store that holds `record` for `stack_id`.
	pub fn holding(stack_id: String, record: Vec<u8>) -> Arc<Self> {
		let records = Mutex::new(HashMap::from([(stack_id, record)]));
		Arc::new(Self { records, ..Self::default() })
	}
}

#[async_trait::async_trait]
impl StackRecords for Arc<MemoryStackRecords> {
	async fn read_stack_record(&self, stack_id: &str) -> Result<Option<Vec<u8>>, GenericError> {
		if self.read_stuck.load(Ordering::SeqCst) {
			return core::future::pending().await;
		}
		if self.read_fails.load(Ordering::SeqCst) {
			return Err("database is corrupt".to_string().into());
		}
		Ok(self.records.lock().expect("records mutex poisoned").get(stack_id).cloned())
	}

	async fn write_stack_record(
		&self,
		stack_id: &str,
		record: Vec<u8>,
		check: ReplaceCheck,
	) -> Result<(), GenericError> {
		if self.stuck.load(Ordering::SeqCst) {
			return core::future::pending().await;
		}
		if self.disk_full.load(Ordering::SeqCst) {
			return Err("disk full".to_string().into());
		}
		let mut records = self.records.lock().expect("records mutex poisoned");
		if records.get(stack_id).is_none_or(|existing| check.replaces(existing)) {
			records.insert(stack_id.to_string(), record);
		}
		Ok(())
	}
}
