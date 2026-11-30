use std::collections::VecDeque;

use super::*;

#[derive(Debug, PartialEq)]
enum Operation {
	Read,
	Prepare(String),
	Upload(Vec<u8>),
	Publish(String),
}

#[derive(Default)]
struct Backend {
	records: VecDeque<Option<String>>,
	operations: Vec<Operation>,
}

#[async_trait]
impl ProfileBackend for Backend {
	type Prepared = String;

	async fn read(&mut self) -> Result<Option<String>> {
		self.operations.push(Operation::Read);
		Ok(self.records.pop_front().flatten())
	}

	async fn prepare(&mut self, text: &str) -> Result<String> {
		self.operations.push(Operation::Prepare(text.to_string()));
		Ok(text.to_string())
	}

	async fn upload(&mut self, bytes: Vec<u8>) -> Result<[u8; 32]> {
		let key = preimage_key(&bytes);
		self.operations.push(Operation::Upload(bytes));
		Ok(key)
	}

	async fn publish(&mut self, prepared: String) -> Result<()> {
		self.records.push_back(Some(prepared.clone()));
		self.operations.push(Operation::Publish(prepared));
		Ok(())
	}
}

const IMAGE: [u8; 3] = [1, 2, 3];

#[tokio::test]
async fn the_record_is_written_only_after_its_avatar_is_stored_and_confirmed_after() {
	let mut backend = Backend { records: [None, None].into(), ..Default::default() };

	let record = publish_avatar(&mut backend, (ImageFormat::Png, IMAGE.to_vec())).await.unwrap();

	let text = record.to_text().unwrap();
	assert_eq!(
		(record.avatar(), backend.operations),
		(
			Some(ProfileAvatar { cid: preimage_key(&IMAGE).into(), format: ImageFormat::Png }),
			vec![
				Operation::Read,
				Operation::Prepare(text.clone()),
				Operation::Upload(IMAGE.to_vec()),
				Operation::Read,
				Operation::Publish(text),
				Operation::Read,
			]
		)
	);
}

#[tokio::test]
async fn a_record_changed_during_the_upload_is_not_overwritten() {
	let mut backend =
		Backend { records: [None, Some("changed".to_string())].into(), ..Default::default() };

	let error = publish_avatar(&mut backend, (ImageFormat::Png, IMAGE.to_vec()))
		.await
		.unwrap_err();

	assert_eq!(
		(error.to_string(), backend.operations.last()),
		(
			"profile changed since it was read; retry to preserve the new record".to_string(),
			Some(&Operation::Read)
		)
	);
}

#[tokio::test]
async fn removing_the_avatar_publishes_the_record_without_it_and_uploads_nothing() {
	let mut with_avatar = ProfileRecord::default();
	with_avatar
		.set_avatar(ProfileAvatar { cid: preimage_key(&IMAGE).into(), format: ImageFormat::Png });
	let original = with_avatar.to_text();
	let mut backend =
		Backend { records: [original.clone(), original].into(), ..Default::default() };

	remove_avatar(&mut backend).await.unwrap();

	let text = ProfileRecord::default().to_text().unwrap();
	assert_eq!(
		backend.operations,
		vec![
			Operation::Read,
			Operation::Prepare(text.clone()),
			Operation::Read,
			Operation::Publish(text),
			Operation::Read,
		]
	);
}

#[tokio::test]
async fn a_profile_without_an_avatar_is_left_unwritten() {
	let mut backend = Backend { records: [None].into(), ..Default::default() };

	let error = remove_avatar(&mut backend).await.unwrap_err();

	assert_eq!(
		(error.to_string(), backend.operations),
		("the profile has no avatar to remove".to_string(), vec![Operation::Read])
	);
}
