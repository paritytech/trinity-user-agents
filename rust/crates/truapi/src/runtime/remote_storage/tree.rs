//! [`Tree`]: the file tree of a product, over any [`BlobBackend`].
//!
//! The tree follows web3-storage's `storage-formats`. Directories are
//! [`DirectoryNode`] blobs and a file is its content plus a [`FileManifest`]
//! blob. Where the root is kept is the backend's business.
//!
//! A write uploads the new blobs (the content, its manifest, then each
//! rewritten directory from the changed entry up to the root) and commits them
//! in one request with the root last. Directories off the changed path keep
//! their blobs.
//!
//! Every blob is encrypted with the product's [`BlobCipher`] before it reaches
//! the backend, and decrypted after it is read back.
//!
//! The format assumes one writer. A commit fails when the root moved since it
//! was read. The write then reads the new root, applies its change again, and
//! retries, so writes from several devices are ordered and none is lost.

use std::collections::HashSet;

use subxt::utils::H256;

use super::{
	backend::{BackendError, BlobBackend, Head},
	cipher::{BlobCipher, CipherError, SEAL_OVERHEAD},
	format::{
		CHUNK_SIZE, DirectoryEntry, DirectoryNode, EntryType, FileManifest, FormatError,
		validate_entry_name,
	},
};
use crate::unix_time::current_unix_secs;

/// How many times a write reads the root again after another device committed
/// first, before it gives up with [`TreeError::Conflict`].
const MAX_WRITE_ATTEMPTS: usize = 4;

/// Longest path, in bytes.
pub const MAX_PATH_LEN: usize = 4096;

/// Why a tree operation failed.
#[derive(Debug, Clone, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[must_use]
pub enum TreeError {
	/// The path is not absolute, has an empty, `.`, `..` or over-long name, or
	/// is longer than [`MAX_PATH_LEN`].
	#[display("invalid path")]
	InvalidPath,
	/// Nothing is at the path.
	#[display("nothing at the path")]
	NotFound,
	/// The path names a directory, or the root, where a file is expected.
	#[display("the path is a directory")]
	PathIsDirectory,
	/// The path names a file where a directory is expected.
	#[display("the path is a file")]
	PathIsFile,
	/// A parent on the path is a file.
	#[display("a parent on the path is a file")]
	ParentIsFile,
	/// Something is already at the path a move goes to.
	#[display("something is already at the path")]
	AlreadyExists,
	/// The directory already holds the most entries the format allows.
	#[display("the directory is full")]
	DirectoryFull,
	/// The change breaks another bound of the format.
	#[display("{_0}")]
	Format(FormatError),
	/// The root, or a blob it refers to, is not part of a file tree.
	#[display("not a file tree: {reason}")]
	NotAFileTree {
		/// What is wrong.
		reason: String,
	},
	/// The backend served a blob or proof that does not verify, or a blob that
	/// does not open with the product's key.
	#[display("the backend served data that does not verify")]
	VerificationFailed,
	/// The backend no longer has a blob the tree refers to.
	#[display("the backend no longer has the data")]
	Lost,
	/// Other devices kept committing first.
	#[display("other writers kept committing first")]
	Conflict,
	/// The plan has no room for the write.
	#[display("the plan has no room for the write")]
	QuotaExhausted,
	/// The backend has no room for anyone.
	#[display("the backend is full")]
	StorageFull,
	/// The backend request failed.
	#[display("{reason}")]
	Backend {
		/// Why.
		reason: String,
	},
}

impl From<BackendError> for TreeError {
	fn from(error: BackendError) -> Self {
		match error {
			BackendError::VerificationFailed => Self::VerificationFailed,
			BackendError::Lost => Self::Lost,
			BackendError::Conflict => Self::Conflict,
			BackendError::QuotaExhausted => Self::QuotaExhausted,
			BackendError::StorageFull => Self::StorageFull,
			error @ BackendError::NoWriteKey => Self::Backend { reason: error.to_string() },
			BackendError::Failed { reason } => Self::Backend { reason },
		}
	}
}

impl From<CipherError> for TreeError {
	fn from(error: CipherError) -> Self {
		match error {
			CipherError::Unauthentic => Self::VerificationFailed,
			CipherError::UnknownParameters => Self::NotAFileTree { reason: error.to_string() },
			CipherError::NoRandomness => Self::Backend { reason: error.to_string() },
		}
	}
}

impl From<FormatError> for TreeError {
	fn from(error: FormatError) -> Self {
		match error {
			FormatError::DirectoryFull => Self::DirectoryFull,
			error => Self::Format(error),
		}
	}
}

/// The root directory, and the backend's head it was read under.
pub struct Root<Marker> {
	/// The head the root was read under. Its `used_bytes` counts blobs no file
	/// refers to any more.
	pub head: Head<Marker>,
	/// The root directory, empty while the product has stored nothing.
	pub node: DirectoryNode,
}

/// A file's content and manifest uploaded and not yet committed, built with
/// [`ContentUpload`].
pub struct UploadedContent {
	manifest: FileManifest,
	manifest_id: H256,
	content_leaf: Option<H256>,
}

impl UploadedContent {
	/// The content's version.
	pub fn version(&self) -> Vec<u8> {
		content_version(&self.manifest)
	}
}

/// The version of the content `manifest` describes: the root over its chunk
/// ids. Opaque to products, and different on every backend.
pub fn content_version(manifest: &FileManifest) -> Vec<u8> {
	manifest.content_root().as_bytes().to_vec()
}

/// What is at a path.
pub enum Found {
	/// A file.
	File {
		/// When it was last stored, in seconds since the Unix epoch.
		modified: u64,
		/// Its manifest.
		manifest: FileManifest,
	},
	/// A directory.
	Directory {
		/// When something under it last changed, in seconds since the Unix
		/// epoch. For the root, the newest of its entries, or 0 when empty.
		modified: u64,
		/// How many entries it holds.
		entries: u32,
	},
}

/// One entry of a listing.
pub struct Listed {
	/// Absolute path of the entry.
	pub path: String,
	/// The entry as its directory holds it.
	pub entry: DirectoryEntry,
}

/// One page of a listing.
pub struct ListPage {
	/// The entries, in path order.
	pub entries: Vec<Listed>,
	/// Whether more entries follow the last one.
	pub more: bool,
}

/// Whether a listing descends into the directories it lists.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Depth {
	/// Only the directory's own entries.
	Shallow,
	/// Every entry below the directory.
	Recursive,
}

/// Uploads a file's content chunk by chunk, as the product hands the chunks
/// over, each encrypted under the file's own content key.
pub struct ContentUpload {
	content_type: String,
	total_size: u64,
	encryption_params: Vec<u8>,
	chunk_ids: Vec<H256>,
}

impl ContentUpload {
	/// An upload into `tree` of a file of `total_size` bytes with MIME type
	/// `content_type`.
	pub fn new<B: BlobBackend>(
		tree: &Tree<'_, B>,
		total_size: u64,
		content_type: String,
	) -> Result<Self, TreeError> {
		let encryption_params = tree.cipher.new_content_key()?.encryption_params();
		Ok(Self { content_type, total_size, encryption_params, chunk_ids: Vec::new() })
	}

	/// Offset of the next chunk to push, or `None` once every chunk is pushed.
	pub fn next_chunk(&self) -> Option<core::ops::Range<u64>> {
		let start = self.chunk_ids.len() as u64 * CHUNK_SIZE as u64;
		(start < self.total_size).then(|| start..self.total_size.min(start + CHUNK_SIZE as u64))
	}

	/// Encrypt and upload the chunk [`Self::next_chunk`] asked for.
	pub async fn push<B: BlobBackend>(
		&mut self,
		tree: &Tree<'_, B>,
		chunk: &[u8],
	) -> Result<(), TreeError> {
		let mut encrypted = chunk.to_vec();
		let index = self.chunk_ids.len() as u64;
		tree.cipher.content_key(&self.encryption_params)?.apply(index, &mut encrypted);
		self.chunk_ids.push(tree.backend.put_chunk(&encrypted).await?);
		Ok(())
	}

	/// Finish the content and upload its manifest, once every chunk is pushed.
	pub async fn finish<B: BlobBackend>(
		self,
		tree: &Tree<'_, B>,
	) -> Result<UploadedContent, TreeError> {
		let content_leaf = tree.backend.finish_content(&self.chunk_ids).await?;
		let mut manifest = FileManifest::try_new(
			tree.backend.bucket_id(),
			self.total_size,
			self.chunk_ids,
			&self.content_type,
		)?;
		manifest.encryption_params = self.encryption_params;
		let manifest_id = tree.put_blob(&manifest.to_blob()).await?;
		Ok(UploadedContent { manifest, manifest_id, content_leaf })
	}
}

/// The file tree of one product, kept by `backend` and encrypted with
/// `cipher`.
pub struct Tree<'backend, B> {
	backend: &'backend B,
	cipher: &'backend BlobCipher,
}

impl<'backend, B: BlobBackend> Tree<'backend, B> {
	/// The tree `backend` keeps, encrypted with `cipher`.
	pub fn new(backend: &'backend B, cipher: &'backend BlobCipher) -> Self {
		Self { backend, cipher }
	}

	/// Read the current root.
	pub async fn load_root(&self) -> Result<Root<B::Marker>, TreeError> {
		let head = self.backend.head().await?;
		let Some(root) = head.root else {
			return Ok(Root { head, node: DirectoryNode::new_empty(self.backend.bucket_id()) });
		};
		let not_a_tree = |reason: String| TreeError::NotAFileTree { reason };
		let blob = self.read_blob(root, DirectoryNode::max_blob_len()).await?;
		let node = DirectoryNode::from_blob(&blob)
			.and_then(|node| node.validate().map(|()| node))
			.map_err(|error| not_a_tree(format!("the root is not a directory: {error}")))?;
		if node.bucket_id != self.backend.bucket_id() {
			return Err(not_a_tree(format!("the root belongs to bucket {}", node.bucket_id)));
		}
		Ok(Root { head, node })
	}

	/// What is at `path`.
	pub async fn find(&self, path: &str) -> Result<Found, TreeError> {
		let names = parse_path(path)?;
		let root = self.load_root().await?;
		let entry = match self.locate(root.node, &names).await? {
			Located::Root(node) => {
				let modified = node.children.iter().map(|entry| entry.mtime).max().unwrap_or(0);
				return Ok(Found::Directory { modified, entries: entry_count(&node) });
			},
			Located::Entry(entry) => entry,
		};
		if entry.is_directory() {
			let node = self.read_directory(entry.cid).await?;
			return Ok(Found::Directory { modified: entry.mtime, entries: entry_count(&node) });
		}
		let manifest = self.read_manifest(path, entry.cid).await?;
		Ok(Found::File { modified: entry.mtime, manifest })
	}

	/// The entries below the directory at `directory`, in path order: each
	/// directory comes before its entries, and siblings are ordered by name.
	/// Only paths after `start_after` are listed, at most `max_entries` of
	/// them.
	pub async fn list(
		&self,
		directory: &str,
		depth: Depth,
		start_after: Option<&str>,
		max_entries: usize,
	) -> Result<ListPage, TreeError> {
		let names = parse_path(directory)?;
		let root = self.load_root().await?;
		let node = match self.locate(root.node, &names).await? {
			Located::Root(node) => node,
			Located::Entry(entry) if entry.is_directory() => self.read_directory(entry.cid).await?,
			Located::Entry(_) => return Err(TreeError::PathIsFile),
		};
		let start_after: Option<Vec<&str>> = start_after.map(segments);
		let prefix: String = names.iter().map(|name| format!("/{name}")).collect();
		let mut pending = Vec::new();
		push_children(&mut pending, &prefix, node);
		let mut entries = Vec::new();
		while let Some(listed) = pending.pop() {
			let position = segments(&listed.path);
			let (include, descend) = match &start_after {
				None => (true, true),
				Some(start_after) => (
					position.as_slice() > start_after.as_slice(),
					position.as_slice() >= start_after.as_slice() ||
						start_after.starts_with(&position),
				),
			};
			if include && entries.len() == max_entries {
				return Ok(ListPage { entries, more: true });
			}
			if descend && depth == Depth::Recursive && listed.entry.is_directory() {
				let node = self.read_directory(listed.entry.cid).await?;
				push_children(&mut pending, &listed.path, node);
			}
			if include {
				entries.push(listed);
			}
		}
		Ok(ListPage { entries, more: false })
	}

	/// The sum of the sizes of every file in the tree.
	pub async fn file_bytes(&self) -> Result<u64, TreeError> {
		let mut pending = vec![self.load_root().await?.node];
		let mut total: u64 = 0;
		while let Some(directory) = pending.pop() {
			for entry in directory.children {
				if entry.is_directory() {
					pending.push(self.read_directory(entry.cid).await?);
				} else {
					total = total.saturating_add(entry.size);
				}
			}
		}
		Ok(total)
	}

	/// The manifest of the file at `path`.
	pub async fn manifest(&self, path: &str) -> Result<FileManifest, TreeError> {
		match self.find(path).await? {
			Found::File { manifest, .. } => Ok(manifest),
			Found::Directory { .. } => Err(TreeError::PathIsDirectory),
		}
	}

	/// The verified, decrypted chunks `chunks` of the file `manifest`
	/// describes.
	pub async fn read_chunks(
		&self,
		manifest: &FileManifest,
		chunks: core::ops::Range<u64>,
	) -> Result<Vec<Vec<u8>>, TreeError> {
		let content_key = self.cipher.content_key(&manifest.encryption_params)?;
		let chunk_ids: Vec<H256> = manifest.chunks.iter().map(|chunk| chunk.cid).collect();
		let mut read = self.backend.read_chunks(&chunk_ids, chunks.clone()).await?;
		for (index, chunk) in chunks.zip(&mut read) {
			content_key.apply(index, chunk);
		}
		Ok(read)
	}

	/// The id of every blob the current tree refers to: the root, every
	/// directory and manifest, and every content chunk.
	pub async fn reachable_blobs(&self) -> Result<Vec<H256>, TreeError> {
		let Some(root) = self.backend.head().await?.root else {
			return Ok(Vec::new());
		};
		let mut reachable = vec![root];
		let mut pending = vec![root];
		while let Some(directory) = pending.pop() {
			for entry in self.read_directory(directory).await?.children {
				reachable.push(entry.cid);
				if entry.is_directory() {
					pending.push(entry.cid);
				} else {
					let manifest = self.read_manifest(&entry.to_name_string(), entry.cid).await?;
					reachable.extend(manifest.chunks.iter().map(|chunk| chunk.cid));
				}
			}
		}
		Ok(reachable)
	}

	/// Check that a file could be written at `path` in the current tree,
	/// without uploading anything: the path is valid, no parent is a file, the
	/// path is not a directory, and every directory the write adds an entry to
	/// has room for it.
	pub async fn check_write(&self, path: &str) -> Result<(), TreeError> {
		let names = parse_path(path)?;
		let (name, parents) = names.split_last().ok_or(TreeError::PathIsDirectory)?;
		let root = self.load_root().await?;
		let chain = self.directory_chain(root.node, parents, MissingDirectories::Create).await?;
		if chain[parents.len()].find_child(name).is_some_and(DirectoryEntry::is_directory) {
			return Err(TreeError::PathIsDirectory);
		}
		let mut additions = chain.iter().zip(&names);
		if additions.any(|(directory, name)| !directory.has_room_for(name)) {
			return Err(TreeError::DirectoryFull);
		}
		Ok(())
	}

	/// Put `content` at `path`, creating missing parents and replacing a file
	/// already there, and commit the new root.
	pub async fn write_file(&self, path: &str, content: &UploadedContent) -> Result<(), TreeError> {
		let names = parse_path(path)?;
		let (name, parents) = names.split_last().ok_or(TreeError::PathIsDirectory)?;
		let manifest = &content.manifest;
		let manifest_cid = content.manifest_id;
		let content_leaf = content.content_leaf;
		self.commit_with_retry(|root| async move {
			let mut chain = self.directory_chain(root, parents, MissingDirectories::Create).await?;
			let parent = &mut chain[parents.len()];
			if parent.find_child(name).is_some_and(DirectoryEntry::is_directory) {
				return Err(TreeError::PathIsDirectory);
			}
			let entry = DirectoryEntry::try_new(
				name,
				EntryType::File,
				manifest_cid,
				manifest.total_size,
				current_unix_secs(),
			)?;
			parent.upsert_child(entry)?;
			let mut leaves: Vec<H256> = content_leaf.into_iter().chain([manifest_cid]).collect();
			leaves.extend(self.upload_directories(chain, parents).await?);
			Ok(leaves)
		})
		.await
	}

	/// Remove the file at `path` and commit the new root. Directories the
	/// removal leaves empty are removed too.
	pub async fn remove_file(&self, path: &str) -> Result<(), TreeError> {
		let names = parse_path(path)?;
		let (name, parents) = names.split_last().ok_or(TreeError::PathIsDirectory)?;
		self.commit_with_retry(|root| async move {
			let mut chain = self.directory_chain(root, parents, MissingDirectories::Fail).await?;
			let entry = chain[parents.len()].remove_child(name).ok_or(TreeError::NotFound)?;
			if entry.is_directory() {
				return Err(TreeError::PathIsDirectory);
			}
			prune_empty(&mut chain, parents);
			let parents = &parents[..chain.len() - 1];
			self.upload_directories(chain, parents).await
		})
		.await
	}

	/// Move the file or directory at `from` to `to`, keeping its entry, and
	/// commit the new root. Only the directories on the paths of `from` and
	/// `to` are rewritten. Missing directories on the
	/// path to `to` are created, and directories `from` leaves empty are
	/// removed.
	pub async fn rename(&self, from: &str, to: &str) -> Result<(), TreeError> {
		let from_names = parse_path(from)?;
		let to_names = parse_path(to)?;
		let (Some((from_name, from_parents)), Some((to_name, to_parents))) =
			(from_names.split_last(), to_names.split_last())
		else {
			return Err(TreeError::InvalidPath);
		};
		if to_names.starts_with(&from_names) {
			return Err(TreeError::InvalidPath);
		}
		let shared = from_parents
			.iter()
			.zip(to_parents)
			.take_while(|(from_name, to_name)| from_name == to_name)
			.count();
		self.commit_with_retry(|root| async move {
			let mut from_chain =
				self.directory_chain(root, from_parents, MissingDirectories::Fail).await?;
			let entry =
				from_chain[from_parents.len()].remove_child(from_name).ok_or(TreeError::NotFound)?;
			prune_empty(&mut from_chain, from_parents);
			let kept = shared.min(from_chain.len() - 1);
			let from_branch = from_chain.split_off(kept);
			let branch_names = &from_parents[kept..kept + from_branch.len() - 1];
			let (mut leaves, common) = self.fold_directories(from_branch, branch_names).await?;
			from_chain.push(common);

			let mut to_chain = from_chain;
			for name in &to_parents[kept..] {
				let parent = to_chain.last().expect("the chain starts with the root");
				let next = match parent.find_child(name) {
					Some(entry) if entry.is_directory() => self.read_directory(entry.cid).await?,
					Some(_) => return Err(TreeError::ParentIsFile),
					None => DirectoryNode::new_empty(self.backend.bucket_id()),
				};
				to_chain.push(next);
			}
			let parent = &mut to_chain[to_parents.len()];
			if parent.find_child(to_name).is_some() {
				return Err(TreeError::AlreadyExists);
			}
			let moved =
				DirectoryEntry::try_new(to_name, entry.entry_type, entry.cid, entry.size, entry.mtime)?;
			parent.upsert_child(moved)?;
			leaves.extend(self.upload_directories(to_chain, to_parents).await?);
			Ok(leaves)
		})
		.await
	}

	/// Apply `change` to the current root and commit the leaves it returns,
	/// the new root last, retrying on a fresh root while other devices commit
	/// first.
	async fn commit_with_retry<F, Change>(&self, change: Change) -> Result<(), TreeError>
	where
		Change: Fn(DirectoryNode) -> F,
		F: Future<Output = Result<Vec<H256>, TreeError>>,
	{
		for _ in 0..MAX_WRITE_ATTEMPTS {
			let Root { head, node } = self.load_root().await?;
			let leaves = change(node).await?;
			match self.backend.commit(&head, &commit_order(&leaves)).await {
				Err(BackendError::Conflict) => continue,
				result => return Ok(result?),
			}
		}
		Err(TreeError::Conflict)
	}

	/// Rewrite `chain`, the directories along `names` starting with the root,
	/// from the bottom up, upload each, and return their CIDs, the root's
	/// last.
	async fn upload_directories(
		&self,
		chain: Vec<DirectoryNode>,
		names: &[&str],
	) -> Result<Vec<H256>, TreeError> {
		let (mut cids, root) = self.fold_directories(chain, names).await?;
		cids.push(self.put_blob(&root.to_blob()).await?);
		Ok(cids)
	}

	/// Upload every directory of `chain`, the directories along `names`, but
	/// the first, from the bottom up, each into its parent's entry. Returns
	/// their CIDs and the first directory, not uploaded.
	async fn fold_directories(
		&self,
		mut chain: Vec<DirectoryNode>,
		names: &[&str],
	) -> Result<(Vec<H256>, DirectoryNode), TreeError> {
		let mtime = current_unix_secs();
		let mut cids = Vec::with_capacity(names.len());
		for (depth, name) in names.iter().enumerate().rev() {
			let child = chain.pop().expect("the chain has one directory per name, then its top");
			let cid = self.put_blob(&child.to_blob()).await?;
			let entry = DirectoryEntry::try_new(name, EntryType::Directory, cid, 0, mtime)?;
			chain[depth].upsert_child(entry)?;
			cids.push(cid);
		}
		let top = chain.pop().expect("the top is left");
		Ok((cids, top))
	}

	/// The directories along `names`, starting with `root`.
	async fn directory_chain(
		&self,
		root: DirectoryNode,
		names: &[&str],
		missing: MissingDirectories,
	) -> Result<Vec<DirectoryNode>, TreeError> {
		let mut chain = vec![root];
		for (depth, name) in names.iter().enumerate() {
			let next = match chain[depth].find_child(name) {
				Some(entry) if entry.is_directory() => self.read_directory(entry.cid).await?,
				Some(_) => return Err(TreeError::ParentIsFile),
				None if missing == MissingDirectories::Create => {
					DirectoryNode::new_empty(self.backend.bucket_id())
				},
				None => return Err(TreeError::NotFound),
			};
			chain.push(next);
		}
		Ok(chain)
	}

	/// The root, when `names` is empty, or the entry `names` lead to.
	async fn locate(&self, root: DirectoryNode, names: &[&str]) -> Result<Located, TreeError> {
		let Some((name, parents)) = names.split_last() else {
			return Ok(Located::Root(root));
		};
		let chain = self.directory_chain(root, parents, MissingDirectories::Fail).await;
		let chain = match chain {
			Err(TreeError::ParentIsFile) => return Err(TreeError::NotFound),
			chain => chain?,
		};
		let entry = chain[parents.len()].find_child(name).ok_or(TreeError::NotFound)?;
		Ok(Located::Entry(entry.clone()))
	}

	async fn read_manifest(&self, path: &str, cid: H256) -> Result<FileManifest, TreeError> {
		let blob = self.read_blob(cid, FileManifest::max_blob_len()).await?;
		FileManifest::from_blob(&blob)
			.and_then(|manifest| manifest.validate().map(|()| manifest))
			.map_err(|error| TreeError::NotAFileTree { reason: format!("{path}: {error}") })
	}

	async fn read_directory(&self, cid: H256) -> Result<DirectoryNode, TreeError> {
		let blob = self.read_blob(cid, DirectoryNode::max_blob_len()).await?;
		DirectoryNode::from_blob(&blob)
			.and_then(|node| node.validate().map(|()| node))
			.map_err(|error| TreeError::NotAFileTree { reason: error.to_string() })
	}

	/// The blob `id`, of at most `max_len` bytes once opened, checked against
	/// `id` and opened with the product's key.
	async fn read_blob(&self, id: H256, max_len: u64) -> Result<Vec<u8>, TreeError> {
		let sealed = self.backend.read_blob(id, max_len + SEAL_OVERHEAD).await?;
		Ok(self.cipher.open(&sealed)?)
	}

	/// Seal `blob` and upload it, returning its id.
	async fn put_blob(&self, blob: &[u8]) -> Result<H256, TreeError> {
		Ok(self.backend.put_blob(&self.cipher.seal(blob)?).await?)
	}
}

/// The root, or an entry of a directory.
enum Located {
	Root(DirectoryNode),
	Entry(DirectoryEntry),
}

/// What reading the directories along a path does with one that is missing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum MissingDirectories {
	/// Use a new empty directory, for a write that creates its parents.
	Create,
	/// Fail with [`TreeError::NotFound`].
	Fail,
}

/// Split an absolute path into its names. `/` is the root and has none.
pub fn parse_path(path: &str) -> Result<Vec<&str>, TreeError> {
	if path.len() > MAX_PATH_LEN {
		return Err(TreeError::InvalidPath);
	}
	let rest = path.strip_prefix('/').ok_or(TreeError::InvalidPath)?;
	if rest.is_empty() {
		return Ok(Vec::new());
	}
	let names: Result<Vec<&str>, FormatError> = rest
		.split('/')
		.map(|name| validate_entry_name(name.as_bytes()).map(|()| name))
		.collect();
	names.map_err(|_| TreeError::InvalidPath)
}

/// The names of `path`, for ordering paths in a listing.
fn segments(path: &str) -> Vec<&str> {
	path.split('/').filter(|name| !name.is_empty()).collect()
}

/// Queue `directory`'s children, under `prefix`, so that they pop in name
/// order.
fn push_children(pending: &mut Vec<Listed>, prefix: &str, directory: DirectoryNode) {
	for entry in directory.children.into_iter().rev() {
		pending.push(Listed { path: format!("{prefix}/{}", entry.to_name_string()), entry });
	}
}

/// Drop the directories at the end of `chain`, the directories along
/// `names` starting with the root, that are empty, each from its parent. The
/// root stays.
fn prune_empty(chain: &mut Vec<DirectoryNode>, names: &[&str]) {
	while chain.len() > 1 && chain.last().is_some_and(|directory| directory.children.is_empty()) {
		chain.pop();
		let name = names[chain.len() - 1];
		chain.last_mut().expect("the root is left").remove_child(name);
	}
}

fn entry_count(directory: &DirectoryNode) -> u32 {
	u32::try_from(directory.children.len()).expect("a directory holds at most 1024 entries")
}

/// `cids` in commit order: each once, in first occurrence order, with the last
/// CID, the root, last.
fn commit_order(cids: &[H256]) -> Vec<H256> {
	let Some((root, rest)) = cids.split_last() else {
		return Vec::new();
	};
	let mut seen = HashSet::from([*root]);
	let mut order: Vec<H256> = rest.iter().copied().filter(|cid| seen.insert(*cid)).collect();
	order.push(*root);
	order
}
