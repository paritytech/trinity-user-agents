mod fake_provider;
mod memory_backend;

use std::sync::Arc;

use futures::executor::block_on;
use subxt::utils::H256;

use self::{fake_provider::FakeProvider, memory_backend::MemoryBackend};
use super::{
	backend::BlobBackend,
	capacity::CapacityBackend,
	chain::{Agreement, AgreementChange, AnchorClock, ProviderSettings},
	format::{
		CHUNK_SIZE, DirectoryEntry, DirectoryNode, EntryType, FileManifest, FormatError,
		compute_cid,
	},
	cipher::BlobCipher,
	key::RemoteStorageKey,
	plan::{PlanError, PlanSteps, PlanTarget, PricedChange, funded_until, plan_steps},
	proofs::{Commitment, MmrLeaf, MmrProof, hash_leaf},
	provider::ProviderClient,
	tree::{ContentUpload, Depth, Found, Tree, TreeError, content_version, parse_path},
};
use crate::platform::ProductId;

const BUCKET: u64 = 7;

fn h256(hex: &str) -> H256 {
	hex.parse().expect("test hashes are hex")
}

/// 600,000 bytes, three chunks, the last one short: the content the upstream
/// vectors were produced from.
fn vector_content() -> Vec<u8> {
	(0..600_000u32).map(|index| (index % 251) as u8).collect()
}

fn manifest_of(content: &[u8], content_type: &str) -> FileManifest {
	let hashes = content.chunks(CHUNK_SIZE).map(hash_leaf).collect();
	FileManifest::try_new(BUCKET, content.len() as u64, hashes, content_type)
		.expect("the manifest is in bounds")
}

// The vectors below are what web3-storage's `storage-formats` writes for the
// same values. A product's bucket must stay readable by Capacity's own drive
// clients, so the encoding may not drift from theirs.

#[test]
fn a_file_manifest_encodes_as_storage_formats_does() {
	let content = vector_content();
	let manifest = manifest_of(&content, "image/jpeg");
	assert_eq!(
		hex::encode(manifest.to_blob()),
		"5733465301070000000000000028696d6167652f6a706567c0270900000000000c72c4d1a4e9e61ad0f3d47633d13666d26ee1873fefbf78db34b7504acda60ed300000000060fb6ae297a04e6e6f74e206feb8a656f033b1e6bbd79a85e4bd0576a9fa9af010000005f9d374e451e074a5c7d3468f232661e1d4a9b93b603a04a1db7e6865ff22285020000000000"
	);
	assert_eq!(
		compute_cid(&content),
		h256("c6d2513875542b88be4cf40f90a6de965c4238fbc80bcc0a6241cb19a89633e9"),
		"the content's CID is the root over its chunks"
	);
	assert_eq!(
		manifest.content_root(),
		compute_cid(&content),
		"a manifest names its content's CID"
	);
}

#[test]
fn a_directory_encodes_as_storage_formats_does() {
	let manifest_cid = h256("e122255584c722dbf4d62fe8226c0f09412f040bcd538df833a46d5616ca463a");
	let mut directory = DirectoryNode::new_empty(BUCKET);
	let file =
		DirectoryEntry::try_new("beach.jpg", EntryType::File, manifest_cid, 600_000, 1_700_000_000);
	let subdirectory = DirectoryEntry::try_new(
		"albums",
		EntryType::Directory,
		H256::repeat_byte(9),
		0,
		1_700_000_001,
	);
	directory.upsert_child(file.unwrap()).unwrap();
	directory.upsert_child(subdirectory.unwrap()).unwrap();
	let blob = directory.to_blob();
	assert_eq!(
		hex::encode(&blob),
		"573346530107000000000000000818616c62756d73010909090909090909090909090909090909090909090909090909090909090909000000000000000001f15365000000002462656163682e6a706700e122255584c722dbf4d62fe8226c0f09412f040bcd538df833a46d5616ca463ac02709000000000000f153650000000000"
	);
	assert_eq!(
		compute_cid(&blob),
		h256("873e9639250423f4c75af9115105fc410a9c81d1a546944c12c291c285bd446c")
	);
	assert_eq!(DirectoryNode::from_blob(&blob), Ok(directory));
}

#[test]
fn the_largest_blobs_match_storage_formats() {
	assert_eq!(
		(DirectoryNode::max_blob_len(), FileManifest::max_blob_len()),
		(335_121, 2_380_703),
		"a directory or manifest read is cut at these lengths, so a smaller bound would reject \
		 trees upstream writes"
	);
}

#[test]
fn a_blob_of_another_format_version_is_refused() {
	let mut blob = DirectoryNode::new_empty(BUCKET).to_blob();
	blob[4] = 2;
	assert_eq!(DirectoryNode::from_blob(&blob), Err(FormatError::UnsupportedVersion(2)));
}

#[test]
fn a_directory_with_unsorted_children_is_invalid() {
	let entry = |name| DirectoryEntry::try_new(name, EntryType::File, H256::zero(), 1, 0).unwrap();
	let directory = DirectoryNode {
		bucket_id: BUCKET,
		children: vec![entry("b"), entry("a")],
		metadata: Vec::new(),
	};
	assert_eq!(
		directory.validate(),
		Err(FormatError::InvalidDirectory),
		"lookups binary search the children, so an unsorted directory hides entries"
	);
}

#[test]
fn paths_are_absolute_with_plain_names() {
	assert_eq!(parse_path("/albums/2026/beach.jpg"), Ok(vec!["albums", "2026", "beach.jpg"]));
	assert_eq!(parse_path("/"), Ok(vec![]));
	for invalid in
		["albums/beach.jpg", "/albums//beach.jpg", "/albums/../beach.jpg", "/albums/", ""]
	{
		assert_eq!(parse_path(invalid), Err(TreeError::InvalidPath), "{invalid:?}");
	}
}

/// MMR proofs `storage-primitives` built for five leaves.
fn vector_leaf(index: u64) -> MmrLeaf {
	MmrLeaf {
		leaf_version: 1,
		data_root: H256::from_low_u64_be(index + 1),
		data_size: 100 * index + 1,
		total_size: 1000 * (index + 1),
	}
}

fn vector_commitment() -> Commitment {
	Commitment {
		mmr_root: h256("6268daac48666580d93a153dcc5dd70178de606e326cd14ff83db27812559411"),
		start_seq: 0,
		leaf_count: 5,
	}
}

fn vector_proof(index: u64) -> MmrProof {
	let items = match index {
		2 => vec![
			"c1625ec6fc583d4179c5fda2e9424e76135135c25e9d1b4a7d4c512ff82ca388",
			"073c896051e6b28404d3ad87e724d6692ead660a047c0ac62394b9a9d3da2793",
			"77ea40dfca17fd907cd61d25dae6d2f766fbb4ef779b9d6a27f44b8383b57202",
		],
		4 => vec!["dad6f4d2395733bc4d8cedd4bd5ac01e282a819b3f6149db5f203569a38d3b15"],
		_ => unreachable!("the vectors cover leaves 2 and 4"),
	};
	MmrProof { leaf: vector_leaf(index), items: items.into_iter().map(h256).collect() }
}

#[test]
fn storage_primitives_proofs_verify() {
	for index in [2, 4] {
		assert!(vector_proof(index).verifies(index, &vector_commitment()), "leaf {index}");
	}
}

#[test]
fn a_proof_proves_only_its_leaf_of_its_commitment() {
	let commitment = vector_commitment();
	assert!(
		!vector_proof(4).verifies(3, &commitment),
		"a proof for the last leaf must not pass for another, or a provider could serve an old root"
	);
	let longer = Commitment { leaf_count: 6, ..commitment };
	assert!(!vector_proof(4).verifies(4, &longer));
	let mut tampered = vector_proof(2);
	tampered.items[1] = H256::zero();
	assert!(!tampered.verifies(2, &commitment));
}

fn key() -> RemoteStorageKey {
	RemoteStorageKey::from_root_entropy_source(&[1; 32], &ProductId::for_test("photos.dot"))
}

fn cipher() -> BlobCipher {
	BlobCipher::new(*key().encryption_key())
}

fn client(provider: &Arc<FakeProvider>) -> ProviderClient {
	ProviderClient::new(provider.clone(), "http://provider".to_string(), key())
}

/// Store `content` at `path` and return its version.
async fn store<B: BlobBackend>(
	tree: &Tree<'_, B>,
	path: &str,
	content: &[u8],
) -> Result<Vec<u8>, TreeError> {
	let mut upload =
		ContentUpload::new(tree, content.len() as u64, "application/octet-stream".to_string())?;
	while let Some(range) = upload.next_chunk() {
		upload.push(tree, &content[range.start as usize..range.end as usize]).await?;
	}
	let content = upload.finish(tree).await?;
	tree.write_file(path, &content).await?;
	Ok(content.version())
}

async fn read<B: BlobBackend>(tree: &Tree<'_, B>, path: &str) -> Result<Vec<u8>, TreeError> {
	let manifest = tree.manifest(path).await?;
	Ok(tree.read_chunks(&manifest, 0..manifest.chunks.len() as u64).await?.concat())
}

/// Every path in the tree, files and directories, in listing order.
async fn paths<B: BlobBackend>(tree: &Tree<'_, B>) -> Vec<String> {
	let page = tree.list("/", Depth::Recursive, None, 1000).await.expect("the tree lists");
	page.entries.into_iter().map(|listed| listed.path).collect()
}

/// Every file in the tree.
async fn files<B: BlobBackend>(tree: &Tree<'_, B>) -> Vec<String> {
	let page = tree.list("/", Depth::Recursive, None, 1000).await.expect("the tree lists");
	let files = page.entries.into_iter().filter(|listed| !listed.entry.is_directory());
	files.map(|listed| listed.path).collect()
}

/// How many of the provider's requests so far are `request`.
fn count(provider: &FakeProvider, request: &str) -> usize {
	provider.requests().iter().filter(|(sent, _)| sent == request).count()
}

/// Run `$scenario`, an async function generic over the backend, on a fresh
/// tree in a Capacity bucket, then on a fresh tree whose blobs are addressed
/// as on Levity. A function value cannot stand for both instantiations with
/// their borrowed backends, so this is a macro.
macro_rules! on_both_backends {
	($scenario:ident) => {{
		let provider = Arc::new(FakeProvider::default());
		let client = client(&provider);
		let backend = CapacityBackend::new(&client, BUCKET);
		let cipher = cipher();
		block_on($scenario(Tree::new(&backend, &cipher)));
		let backend = MemoryBackend::default();
		block_on($scenario(Tree::new(&backend, &cipher)));
	}};
}

// Each scenario below runs on both backends: a product sees the same
// filesystem whichever one keeps it.

async fn stored_files_read_back_through_their_paths<B: BlobBackend>(tree: Tree<'_, B>) {
	let content = vector_content();
	store(&tree, "/albums/2026/beach.jpg", &content).await.expect("the file stores");
	store(&tree, "/notes.txt", b"hello").await.expect("the file stores");
	assert_eq!(read(&tree, "/albums/2026/beach.jpg").await, Ok(content));
	assert_eq!(read(&tree, "/notes.txt").await, Ok(b"hello".to_vec()));
	assert_eq!(files(&tree).await, ["/albums/2026/beach.jpg", "/notes.txt"]);
}

#[test]
fn a_stored_file_reads_back_through_its_path() {
	on_both_backends!(stored_files_read_back_through_their_paths);
}

async fn replacing_and_removing<B: BlobBackend>(tree: Tree<'_, B>) {
	let first = store(&tree, "/notes.txt", b"first").await.unwrap();
	let second = store(&tree, "/notes.txt", b"second").await.unwrap();
	assert_ne!(first, second, "a product compares versions to see that a file changed");
	assert_eq!(read(&tree, "/notes.txt").await, Ok(b"second".to_vec()));
	tree.remove_file("/notes.txt").await.expect("the file removes");
	assert_eq!(read(&tree, "/notes.txt").await, Err(TreeError::NotFound));
	assert_eq!(tree.remove_file("/notes.txt").await, Err(TreeError::NotFound));
	assert!(paths(&tree).await.is_empty());
}

#[test]
fn storing_at_a_path_replaces_the_file_and_removing_drops_it() {
	on_both_backends!(replacing_and_removing);
}

async fn an_empty_tree_and_an_empty_file<B: BlobBackend>(tree: Tree<'_, B>) {
	assert!(paths(&tree).await.is_empty(), "storage with no root holds nothing");
	assert!(
		matches!(tree.find("/").await, Ok(Found::Directory { modified: 0, entries: 0 })),
		"`describe(\"/\")` works before the first write"
	);
	store(&tree, "/empty", b"").await.expect("an empty file stores");
	assert_eq!(read(&tree, "/empty").await, Ok(Vec::new()));
}

#[test]
fn storage_starts_empty_and_holds_empty_files() {
	on_both_backends!(an_empty_tree_and_an_empty_file);
}

async fn describing<B: BlobBackend>(tree: Tree<'_, B>) {
	let version = store(&tree, "/albums/beach.jpg", b"waves").await.unwrap();
	store(&tree, "/albums/hill.jpg", b"grass").await.unwrap();
	let Ok(Found::File { manifest, modified }) = tree.find("/albums/beach.jpg").await else {
		panic!("a stored file is found");
	};
	assert_eq!(
		(manifest.total_size, content_version(&manifest), manifest.mime_type),
		(5, version, b"application/octet-stream".to_vec())
	);
	assert!(modified > 0, "the file records when it was stored");
	assert!(
		matches!(tree.find("/albums").await, Ok(Found::Directory { entries: 2, .. })),
		"a product sees how close a directory is to full"
	);
	assert!(
		matches!(tree.find("/").await, Ok(Found::Directory { entries: 1, .. })),
		"the root counts only its own entries"
	);
	assert!(
		matches!(tree.find("/albums/beach.jpg/x").await, Err(TreeError::NotFound)),
		"nothing can be below a file"
	);
}

#[test]
fn describing_reports_a_file_and_a_directory() {
	on_both_backends!(describing);
}

async fn listing<B: BlobBackend>(tree: Tree<'_, B>) {
	for path in ["/a.txt", "/a/x", "/a/y/z", "/b"] {
		store(&tree, path, b"data").await.unwrap();
	}
	let expected = ["/a", "/a/x", "/a/y", "/a/y/z", "/a.txt", "/b"];
	assert_eq!(paths(&tree).await, expected, "each directory comes before its entries");
	let mut paged = Vec::new();
	let mut start_after = None;
	loop {
		let page = tree.list("/", Depth::Recursive, start_after.as_deref(), 2).await.unwrap();
		paged.extend(page.entries.iter().map(|listed| listed.path.clone()));
		if !page.more {
			break;
		}
		start_after = page.entries.last().map(|listed| listed.path.clone());
	}
	assert_eq!(paged, expected, "a page starts right after the previous one");
	let shallow = tree.list("/a", Depth::Shallow, None, 1000).await.unwrap();
	let shallow: Vec<String> = shallow.entries.into_iter().map(|listed| listed.path).collect();
	assert_eq!(shallow, ["/a/x", "/a/y"]);
	assert_eq!(
		tree.list("/b", Depth::Shallow, None, 1000).await.map(drop),
		Err(TreeError::PathIsFile)
	);
	assert_eq!(
		tree.list("/c", Depth::Shallow, None, 1000).await.map(drop),
		Err(TreeError::NotFound)
	);
}

#[test]
fn listing_pages_through_every_entry_once_in_path_order() {
	on_both_backends!(listing);
}

async fn pruning<B: BlobBackend>(tree: Tree<'_, B>) {
	store(&tree, "/kept.txt", b"kept").await.unwrap();
	store(&tree, "/albums/2026/beach.jpg", b"waves").await.unwrap();
	tree.remove_file("/albums/2026/beach.jpg").await.unwrap();
	assert_eq!(paths(&tree).await, ["/kept.txt"], "the filesystem never holds an empty directory");
	assert_eq!(tree.remove_file("/kept.txt/x").await, Err(TreeError::ParentIsFile));
}

#[test]
fn removing_the_last_file_of_a_directory_removes_the_directory() {
	on_both_backends!(pruning);
}

async fn moving<B: BlobBackend>(tree: Tree<'_, B>) {
	let content = vector_content();
	store(&tree, "/photos/2026/beach.jpg", &content).await.unwrap();
	store(&tree, "/photos/2026/hill.jpg", b"grass").await.unwrap();
	let Ok(Found::File { manifest, modified }) = tree.find("/photos/2026/beach.jpg").await else {
		panic!("the file is stored");
	};
	tree.rename("/photos/2026", "/archive/2026").await.expect("the directory moves");
	assert_eq!(
		paths(&tree).await,
		["/archive", "/archive/2026", "/archive/2026/beach.jpg", "/archive/2026/hill.jpg"],
		"`/photos` is left empty, so it goes"
	);
	assert!(
		matches!(
			tree.find("/archive/2026/beach.jpg").await,
			Ok(Found::File { manifest: moved, modified: moved_at })
				if moved == manifest && moved_at == modified
		),
		"a moved file keeps its version, size, content type and modified time"
	);
	assert_eq!(read(&tree, "/archive/2026/beach.jpg").await, Ok(content));
}

#[test]
fn moving_a_directory_moves_everything_under_it_and_prunes_what_it_leaves() {
	on_both_backends!(moving);
}

async fn refused_moves<B: BlobBackend>(tree: Tree<'_, B>) {
	store(&tree, "/a/x", b"x").await.unwrap();
	store(&tree, "/b", b"b").await.unwrap();
	assert_eq!(tree.rename("/a/x", "/b").await, Err(TreeError::AlreadyExists));
	assert_eq!(tree.rename("/missing", "/c").await, Err(TreeError::NotFound));
	assert_eq!(tree.rename("/a", "/a/inner").await, Err(TreeError::InvalidPath));
	assert_eq!(tree.rename("/", "/c").await, Err(TreeError::InvalidPath));
	assert_eq!(tree.rename("/a/x", "/b/x").await, Err(TreeError::ParentIsFile));
	assert_eq!(files(&tree).await, ["/a/x", "/b"], "a refused move changes nothing");
}

#[test]
fn a_move_never_overwrites_and_never_moves_a_directory_into_itself() {
	on_both_backends!(refused_moves);
}

async fn checked_writes<B: BlobBackend>(tree: Tree<'_, B>) {
	store(&tree, "/a/x", b"x").await.unwrap();
	assert_eq!(tree.check_write("/a").await, Err(TreeError::PathIsDirectory));
	assert_eq!(tree.check_write("/").await, Err(TreeError::PathIsDirectory));
	assert_eq!(tree.check_write("/a/x/y").await, Err(TreeError::ParentIsFile));
	let too_long = format!("/{}", ["n"; 2049].join("/"));
	assert_eq!(tree.check_write(&too_long).await, Err(TreeError::InvalidPath));
	assert_eq!(tree.check_write("/a/new/file").await, Ok(()));
}

#[test]
fn a_write_is_checked_against_the_tree() {
	on_both_backends!(checked_writes);
}

#[test]
fn a_second_client_finds_the_same_tree_from_the_bucket_alone() {
	let provider = Arc::new(FakeProvider::default());
	let cipher = cipher();
	block_on(async {
		let first = client(&provider);
		let backend = CapacityBackend::new(&first, BUCKET);
		store(&Tree::new(&backend, &cipher), "/notes.txt", b"hello").await.unwrap();
		let second = client(&provider);
		let backend = CapacityBackend::new(&second, BUCKET);
		assert_eq!(
			read(&Tree::new(&backend, &cipher), "/notes.txt").await,
			Ok(b"hello".to_vec()),
			"another device knows only the bucket, and finds the root as its last leaf"
		);
	});
}

#[test]
fn an_empty_file_has_no_content_leaf() {
	let provider = Arc::new(FakeProvider::default());
	let client = client(&provider);
	let backend = CapacityBackend::new(&client, BUCKET);
	let cipher = cipher();
	block_on(store(&Tree::new(&backend, &cipher), "/empty", b"")).unwrap();
	assert_eq!(provider.leaf_count(), 2, "the manifest and the root, and no content leaf");
}

#[test]
fn a_write_retries_on_the_root_another_device_committed() {
	let provider = Arc::new(FakeProvider::default());
	let client = client(&provider);
	let backend = CapacityBackend::new(&client, BUCKET);
	let cipher = cipher();
	let tree = Tree::new(&backend, &cipher);
	block_on(async {
		store(&tree, "/first.txt", b"one").await.unwrap();
		// The write reads the commitment to load the root, then again just before
		// committing. Another device commits in between.
		provider.another_device_commits_after(0);
		store(&tree, "/second.txt", b"two").await.expect("the write lands on the newer root");
		let paths = files(&tree).await;
		assert_eq!(paths.len(), 3, "neither device's write is lost: {paths:?}");
		assert!(paths[1].starts_with("/from-another-device"), "{paths:?}");
	});
}

#[test]
fn a_write_gives_up_while_other_writers_keep_committing() {
	let provider = Arc::new(FakeProvider::default());
	let client = client(&provider);
	let backend = CapacityBackend::new(&client, BUCKET);
	let cipher = cipher();
	let tree = Tree::new(&backend, &cipher);
	block_on(async {
		store(&tree, "/first.txt", b"one").await.unwrap();
		provider.another_device_always_commits();
		assert_eq!(store(&tree, "/second.txt", b"two").await, Err(TreeError::Conflict));
	});

	let backend = MemoryBackend::default();
	let tree = Tree::new(&backend, &cipher);
	block_on(async {
		backend.conflict_next(2);
		store(&tree, "/first.txt", b"one").await.expect("a few conflicts are retried");
		backend.conflict_next(usize::MAX);
		assert_eq!(store(&tree, "/second.txt", b"two").await, Err(TreeError::Conflict));
		assert_eq!(files(&tree).await, ["/first.txt"]);
	});
}

#[test]
fn an_upload_that_never_finishes_leaves_the_tree_unchanged() {
	let provider = Arc::new(FakeProvider::default());
	let client = client(&provider);
	let backend = CapacityBackend::new(&client, BUCKET);
	let cipher = cipher();
	let tree = Tree::new(&backend, &cipher);
	block_on(async {
		store(&tree, "/kept.txt", b"kept").await.unwrap();
		let leaves = provider.leaf_count();
		let mut upload = ContentUpload::new(&tree, CHUNK_SIZE as u64 * 2, String::new()).unwrap();
		upload.push(&tree, &[0; CHUNK_SIZE]).await.unwrap();
		drop(upload);
		assert_eq!(provider.leaf_count(), leaves, "uploaded chunks are not committed");
		assert_eq!(files(&tree).await, ["/kept.txt"]);
	});
}

#[test]
fn a_blob_that_does_not_verify_fails_the_read() {
	let provider = Arc::new(FakeProvider::default());
	let client = client(&provider);
	let backend = CapacityBackend::new(&client, BUCKET);
	let cipher = cipher();
	block_on(async {
		let tree = Tree::new(&backend, &cipher);
		store(&tree, "/notes.txt", b"hello").await.unwrap();
		provider.corrupt_reads();
		assert_eq!(read(&tree, "/notes.txt").await, Err(TreeError::VerificationFailed));
	});

	let backend = MemoryBackend::default();
	block_on(async {
		let tree = Tree::new(&backend, &cipher);
		store(&tree, "/notes.txt", b"hello").await.unwrap();
		backend.corrupt_reads();
		assert_eq!(read(&tree, "/notes.txt").await, Err(TreeError::VerificationFailed));
	});
}

#[test]
fn a_tree_written_with_another_key_does_not_open() {
	let backend = MemoryBackend::default();
	let mine = cipher();
	let theirs = BlobCipher::new([9; 32]);
	block_on(async {
		store(&Tree::new(&backend, &theirs), "/notes.txt", b"hello").await.unwrap();
		assert_eq!(
			Tree::new(&backend, &mine).find("/notes.txt").await.map(drop),
			Err(TreeError::VerificationFailed),
			"a root sealed with another key is not taken for this product's"
		);
	});
}

#[test]
fn backends_see_neither_names_nor_content() {
	let content = vector_content();
	let name = b"holiday-in-lisbon.jpg";

	let backend = MemoryBackend::default();
	let cipher = cipher();
	block_on(store(&Tree::new(&backend, &cipher), "/holiday-in-lisbon.jpg", &content)).unwrap();
	let contains = |haystack: &[u8], needle: &[u8]| {
		haystack.windows(needle.len()).any(|window| window == needle)
	};
	for blob in backend.stored() {
		assert!(!contains(&blob, name), "a file name reached the backend");
		assert!(!contains(&blob, &content[..64]), "file content reached the backend");
	}
}

#[test]
fn moving_a_file_uploads_only_directories() {
	let provider = Arc::new(FakeProvider::default());
	let client = client(&provider);
	let backend = CapacityBackend::new(&client, BUCKET);
	let cipher = cipher();
	let tree = Tree::new(&backend, &cipher);
	block_on(async {
		store(&tree, "/a/keep.txt", b"kept").await.unwrap();
		store(&tree, "/a/beach.jpg", &vector_content()).await.unwrap();
		let (uploads, commits) = (count(&provider, "PUT /node"), count(&provider, "POST /commit"));
		tree.rename("/a/beach.jpg", "/b/beach.jpg").await.expect("the file moves");
		assert_eq!(
			(count(&provider, "PUT /node") - uploads, count(&provider, "POST /commit") - commits),
			(3, 1),
			"`/a`, `/b` and the root, in one commit, and none of the file's content"
		);
	});
}

#[test]
fn checking_a_write_uploads_nothing() {
	let provider = Arc::new(FakeProvider::default());
	let client = client(&provider);
	let backend = CapacityBackend::new(&client, BUCKET);
	let cipher = cipher();
	let tree = Tree::new(&backend, &cipher);
	block_on(async {
		store(&tree, "/a/x", b"x").await.unwrap();
		let uploads = count(&provider, "PUT /node");
		assert_eq!(tree.check_write("/a/new/file").await, Ok(()));
		assert_eq!(tree.check_write("/a").await, Err(TreeError::PathIsDirectory));
		assert_eq!(count(&provider, "PUT /node"), uploads, "checking uploads nothing");
	});
}

#[test]
fn reachable_blobs_name_every_blob_the_tree_uses() {
	let backend = MemoryBackend::default();
	let cipher = cipher();
	let tree = Tree::new(&backend, &cipher);
	block_on(async {
		store(&tree, "/a/old.txt", b"old").await.unwrap();
		tree.remove_file("/a/old.txt").await.unwrap();
		store(&tree, "/a/b/notes.txt", &vector_content()).await.unwrap();
		let reachable = tree.reachable_blobs().await.unwrap();
		// The root, `/a`, `/a/b`, the manifest and three content chunks.
		assert_eq!(reachable.len(), 7, "{reachable:?}");
		assert!(
			backend.stored().len() > reachable.len(),
			"blobs of removed files and older roots are not renewed"
		);
	});
}

#[test]
fn a_full_directory_has_room_only_for_a_replacement() {
	let mut directory = DirectoryNode::new_empty(BUCKET);
	for index in 0..1024 {
		let entry =
			DirectoryEntry::try_new(&format!("{index}"), EntryType::File, H256::zero(), 0, 0)
				.unwrap();
		directory.upsert_child(entry).unwrap();
	}
	assert!(directory.has_room_for("7"), "replacing a file adds no entry");
	assert!(!directory.has_room_for("new"), "a 1025th entry breaks the format");
	assert_eq!(
		TreeError::from(FormatError::DirectoryFull),
		TreeError::DirectoryFull,
		"a product sees a full directory as `DirectoryFull`"
	);
}

#[test]
fn provider_requests_are_signed_by_the_bucket_owner() {
	let provider = Arc::new(FakeProvider::default());
	let client = client(&provider);
	let backend = CapacityBackend::new(&client, BUCKET);
	let cipher = cipher();
	block_on(store(&Tree::new(&backend, &cipher), "/notes.txt", b"hello")).unwrap();
	let owner = schnorrkel::PublicKey::from_bytes(&key().account_id()).unwrap();
	for (request, authorization) in provider.requests() {
		let authorization = authorization.unwrap_or_else(|| panic!("{request} is not signed"));
		let credentials =
			authorization.strip_prefix("Web3Storage 0x").expect("the provider's scheme");
		let (public_key, rest) = credentials.split_once(":0x").unwrap();
		let (signature, timestamp) = rest.split_once(':').unwrap();
		assert_eq!(public_key, hex::encode(owner.to_bytes()), "{request} names the bucket owner");
		let method = request.split_once(' ').unwrap().0;
		let message = format!("web3storage:{method}:{BUCKET}:{timestamp}");
		let signature =
			schnorrkel::Signature::from_bytes(&hex::decode(signature).unwrap()).unwrap();
		assert!(
			owner.verify_simple(b"substrate", message.as_bytes(), &signature).is_ok(),
			"the provider checks this signature before it lets {request} touch the bucket"
		);
	}
}

#[test]
fn every_device_derives_one_key_per_product() {
	let photos = ProductId::for_test("photos.dot");
	let drive = ProductId::for_test("drive.dot");
	let account = |source: [u8; 32], product: &ProductId| {
		RemoteStorageKey::from_root_entropy_source(&source, product).account_id()
	};
	assert_eq!(
		account([1; 32], &photos),
		account([1; 32], &photos),
		"a second device finds the bucket"
	);
	assert_ne!(account([1; 32], &photos), account([1; 32], &drive), "products cannot link buckets");
	assert_ne!(account([1; 32], &photos), account([2; 32], &photos));
	let encryption = |source: [u8; 32], product: &ProductId| {
		*RemoteStorageKey::from_root_entropy_source(&source, product).encryption_key()
	};
	assert_eq!(
		encryption([1; 32], &photos),
		encryption([1; 32], &photos),
		"a second device opens the files"
	);
	assert_ne!(encryption([1; 32], &photos), encryption([1; 32], &drive));
	assert_ne!(
		encryption([1; 32], &photos),
		account([1; 32], &photos),
		"the encryption key is not the public account id"
	);
}

const PROVIDER: ProviderSettings =
	ProviderSettings { price_per_byte: 2, min_duration: 10, max_duration: 1_000 };
const CLOCK: AnchorClock = AnchorClock { block: 100, block_time_millis: 6_000 };
const NOW: u64 = 1_000_000;

/// The time `blocks` anchor blocks from now, in seconds.
fn in_blocks(blocks: u64) -> u64 {
	NOW + blocks * CLOCK.block_time_millis / 1000
}

fn agreement(max_bytes: u64, expires_at: u32) -> Agreement {
	Agreement { provider: [3; 32], max_bytes, expires_at }
}

#[test]
fn a_first_plan_opens_a_bucket_for_the_whole_target() {
	let target = PlanTarget { bytes: 1_000, funded_until: in_blocks(50) };
	assert_eq!(
		plan_steps(None, &PROVIDER, &CLOCK, NOW, 0, &target),
		Ok(PlanSteps::NewBucket { max_bytes: 1_000, duration: 50, price: 2 * 1_000 * 50 })
	);
}

#[test]
fn extending_then_topping_up_charges_the_target_once() {
	let live = agreement(1_000, 120);
	let target = PlanTarget { bytes: 1_500, funded_until: in_blocks(50) };
	let steps = plan_steps(Some(&live), &PROVIDER, &CLOCK, NOW, 0, &target).unwrap();
	assert_eq!(
		steps,
		PlanSteps::Change {
			changes: vec![
				PricedChange {
					change: AgreementChange::Extend { duration: 50 },
					price: 2 * 1_000 * 50
				},
				PricedChange { change: AgreementChange::TopUp { bytes: 500 }, price: 2 * 500 * 50 },
			]
		}
	);
	assert_eq!(steps.price(), 2 * 1_500 * 50, "bytes × duration of the target, nothing twice");
}

#[test]
fn a_target_picks_only_the_operations_it_needs() {
	let live = agreement(1_000, 120);
	let later = PlanTarget { bytes: 1_000, funded_until: in_blocks(50) };
	let more = PlanTarget { bytes: 1_200, funded_until: in_blocks(20) };
	let same = PlanTarget { bytes: 1_000, funded_until: in_blocks(20) };
	let changes =
		|target: &PlanTarget| match plan_steps(Some(&live), &PROVIDER, &CLOCK, NOW, 0, target) {
			Ok(PlanSteps::Change { changes }) => {
				changes.into_iter().map(|priced| priced.change).collect::<Vec<_>>()
			},
			other => panic!("a live agreement changes in place: {other:?}"),
		};
	assert_eq!(changes(&later), [AgreementChange::Extend { duration: 50 }]);
	assert_eq!(changes(&more), [AgreementChange::TopUp { bytes: 200 }]);
	assert_eq!(changes(&same), [], "the plan already covers the target");
}

#[test]
fn a_target_that_cannot_be_reached_is_refused() {
	let live = agreement(1_000, 120);
	let plan = |agreement: Option<&Agreement>, used: u64, bytes: u64, blocks: u64| {
		plan_steps(
			agreement,
			&PROVIDER,
			&CLOCK,
			NOW,
			used,
			&PlanTarget { bytes, funded_until: in_blocks(blocks) },
		)
	};
	assert_eq!(plan(Some(&live), 900, 800, 50), Err(PlanError::BelowUsage));
	assert_eq!(plan(Some(&agreement(1_000, 100)), 0, 1_000, 50), Err(PlanError::Lapsed));
	assert_eq!(
		plan(None, 0, 1_000, 5_000),
		Err(PlanError::DurationOutOfRange { min_blocks: 10, max_blocks: 1_000 })
	);
	let past = PlanTarget { bytes: 1_000, funded_until: NOW };
	assert_eq!(plan_steps(None, &PROVIDER, &CLOCK, NOW, 0, &past), Err(PlanError::InThePast));
}

#[test]
fn a_smaller_target_waits_for_the_live_agreement_to_end() {
	let live = agreement(1_000, 120);
	let target = PlanTarget { bytes: 800, funded_until: in_blocks(50) };
	assert_eq!(
		plan_steps(Some(&live), &PROVIDER, &CLOCK, NOW, 0, &target),
		Ok(PlanSteps::Deferred { max_bytes: 800, duration: 30, price: 2 * 800 * 30 }),
		"an agreement cannot shrink, so the smaller one covers only the time after the live one ends"
	);
}

#[test]
fn funded_until_counts_the_blocks_the_agreement_has_left() {
	assert_eq!(funded_until(&CLOCK, NOW, 120), in_blocks(20));
	assert_eq!(funded_until(&CLOCK, NOW, 90), NOW, "an expired agreement is funded until now");
}
