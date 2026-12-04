//! Blob format of a remote storage file tree.
//!
//! This is the layout of web3-storage's `storage-formats` crate
//! (<https://github.com/paritytech/web3-storage/tree/dev/clients/storage-formats>),
//! so Capacity's own drive clients can open a product's bucket. Every
//! directory and file manifest is a blob in the bucket: a header
//! ([`FORMAT_MAGIC`] and [`FORMAT_VERSION`]) and the SCALE encoding. A blob is
//! addressed by its CID, its data root ([`compute_cid`]).
//!
//! Upstream bounds its lists with `BoundedVec`, whose SCALE encoding is that of
//! a `Vec`, so the types here use `Vec` and enforce the same bounds when they
//! are built and when they are read.

use parity_scale_codec::{Compact, CompactLen, Decode, DecodeAll, Encode};
use subxt::utils::H256;

use super::proofs::{hash_leaf, merkle_root};

/// Content type stored when the uploader gives none.
pub const DEFAULT_MIME_TYPE: &str = "application/octet-stream";

/// Chunk size of the [`compute_cid`] rule, in bytes (256 KiB). Every chunk of
/// a blob has this size except the last, which can be shorter.
pub const CHUNK_SIZE: usize = 256 * 1024;

/// First bytes of every [`DirectoryNode`] and [`FileManifest`] blob.
pub const FORMAT_MAGIC: [u8; 4] = *b"W3FS";

/// Version of the blob format. Blobs of other versions are rejected.
pub const FORMAT_VERSION: u8 = 1;

const HEADER_LEN: usize = 5;
const MAX_ENTRY_NAME_LEN: usize = 256;
const MAX_DIRECTORY_CHILDREN: usize = 1024;
const MAX_METADATA_ENTRIES: usize = 64;
const MAX_METADATA_KEY_LEN: usize = 64;
const MAX_METADATA_VALUE_LEN: usize = 256;
const MAX_FILE_CHUNKS: usize = 65536;
const MAX_MIME_TYPE_LEN: usize = 128;
const MAX_ENCRYPTION_PARAMS_LEN: usize = 512;

/// Whether an entry is a file or a directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Encode, Decode)]
pub enum EntryType {
	/// A file entry.
	#[codec(index = 0)]
	File,
	/// A directory entry.
	#[codec(index = 1)]
	Directory,
}

/// One entry of a directory.
///
/// `name` is 1 to 256 bytes of UTF-8, has no `/`, and is not `.` or `..`. For a
/// file, `cid` is the CID of its [`FileManifest`] and `size` is the content
/// size. For a directory, `cid` is the CID of its [`DirectoryNode`] and `size`
/// is 0.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct DirectoryEntry {
	/// The entry's name.
	pub name: Vec<u8>,
	/// File or directory.
	pub entry_type: EntryType,
	/// CID of the file's manifest or of the directory's node.
	pub cid: H256,
	/// Content size in bytes for a file, 0 for a directory.
	pub size: u64,
	/// Modification time, in seconds since the Unix epoch.
	pub mtime: u64,
}

impl DirectoryEntry {
	/// An entry, or [`FormatError::InvalidEntryName`] when `name` breaks the
	/// naming rules.
	pub fn try_new(
		name: &str,
		entry_type: EntryType,
		cid: H256,
		size: u64,
		mtime: u64,
	) -> Result<Self, FormatError> {
		validate_entry_name(name.as_bytes())?;
		Ok(Self { name: name.as_bytes().to_vec(), entry_type, cid, size, mtime })
	}

	/// The name, which [`DirectoryNode::validate`] has checked is UTF-8.
	pub fn to_name_string(&self) -> String {
		String::from_utf8_lossy(&self.name).into_owned()
	}

	/// Whether this entry is a directory.
	pub fn is_directory(&self) -> bool {
		self.entry_type == EntryType::Directory
	}
}

/// A metadata key and value: a key of up to 64 bytes and a value of up to 256.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct MetadataEntry {
	/// Metadata key.
	pub key: Vec<u8>,
	/// Metadata value.
	pub value: Vec<u8>,
}

/// A directory and its children.
///
/// `children` are sorted by name bytes and names are unique. `metadata` is
/// reserved and empty.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct DirectoryNode {
	/// The bucket the directory belongs to.
	pub bucket_id: u64,
	/// Child entries, sorted by name bytes.
	pub children: Vec<DirectoryEntry>,
	/// Reserved, empty.
	pub metadata: Vec<MetadataEntry>,
}

impl DirectoryNode {
	/// An empty directory of `bucket_id`.
	pub fn new_empty(bucket_id: u64) -> Self {
		Self { bucket_id, children: Vec::new(), metadata: Vec::new() }
	}

	/// Insert `entry`, or replace the child with the same name, keeping the
	/// children sorted. Fails with [`FormatError::DirectoryFull`] when the
	/// directory already has 1024 children.
	pub fn upsert_child(&mut self, entry: DirectoryEntry) -> Result<(), FormatError> {
		match self.position(&entry.name) {
			Ok(position) => self.children[position] = entry,
			Err(_) if self.children.len() >= MAX_DIRECTORY_CHILDREN => {
				return Err(FormatError::DirectoryFull);
			},
			Err(position) => self.children.insert(position, entry),
		}
		Ok(())
	}

	/// The child called `name`.
	pub fn find_child(&self, name: &str) -> Option<&DirectoryEntry> {
		self.position(name.as_bytes()).ok().map(|position| &self.children[position])
	}

	/// Whether [`Self::upsert_child`] can take an entry called `name`: it
	/// replaces a child of that name, or the directory has room for another.
	pub fn has_room_for(&self, name: &str) -> bool {
		self.find_child(name).is_some() || self.children.len() < MAX_DIRECTORY_CHILDREN
	}

	/// Remove and return the child called `name`.
	pub fn remove_child(&mut self, name: &str) -> Option<DirectoryEntry> {
		self.position(name.as_bytes())
			.ok()
			.map(|position| self.children.remove(position))
	}

	fn position(&self, name: &[u8]) -> Result<usize, usize> {
		self.children.binary_search_by(|entry| entry.name.as_slice().cmp(name))
	}

	/// Check the rules SCALE decoding does not: the bounds, valid, sorted and
	/// unique child names, size 0 on directory entries, and empty `metadata`.
	pub fn validate(&self) -> Result<(), FormatError> {
		if !self.metadata.is_empty() || self.children.len() > MAX_DIRECTORY_CHILDREN {
			return Err(FormatError::InvalidDirectory);
		}
		for entry in &self.children {
			validate_entry_name(&entry.name)?;
			if entry.is_directory() && entry.size != 0 {
				return Err(FormatError::InvalidDirectory);
			}
		}
		if self.children.windows(2).any(|pair| pair[0].name >= pair[1].name) {
			return Err(FormatError::InvalidDirectory);
		}
		Ok(())
	}

	/// The blob of this node: the header, then the SCALE encoding.
	pub fn to_blob(&self) -> Vec<u8> {
		to_blob(self)
	}

	/// Decode a blob written by [`Self::to_blob`].
	pub fn from_blob(bytes: &[u8]) -> Result<Self, FormatError> {
		from_blob(bytes)
	}

	/// The largest blob a directory node can have.
	pub fn max_blob_len() -> u64 {
		let entry = compact_len(MAX_ENTRY_NAME_LEN) + MAX_ENTRY_NAME_LEN + 1 + 32 + 8 + 8;
		let body = 8 + list_len(MAX_DIRECTORY_CHILDREN, entry) + max_metadata_len();
		(HEADER_LEN + body) as u64
	}
}

/// One chunk of a file.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct FileChunk {
	/// Merkle leaf hash of the chunk.
	pub cid: H256,
	/// Position of the chunk in the file, from 0.
	pub sequence: u32,
}

/// How to reassemble a file from its chunks.
///
/// `chunks` lists the hashes of the content's 256 KiB chunks in order, with
/// `sequence` equal to the index. Empty content has no chunks and no stored
/// blob. The content's data root is [`FileManifest::content_root`].
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode)]
pub struct FileManifest {
	/// The bucket the file belongs to.
	pub bucket_id: u64,
	/// MIME type, [`DEFAULT_MIME_TYPE`] when the uploader gave none.
	pub mime_type: Vec<u8>,
	/// Total file size in bytes.
	pub total_size: u64,
	/// The content's chunks, in order.
	pub chunks: Vec<FileChunk>,
	/// Reserved for encryption parameters, empty.
	pub encryption_params: Vec<u8>,
	/// User metadata, sorted by key bytes with unique keys.
	pub user_metadata: Vec<MetadataEntry>,
}

impl FileManifest {
	/// The manifest of content of `total_size` bytes whose chunk hashes, in
	/// order, are `chunk_hashes`. Fails with [`FormatError::ContentTooLarge`]
	/// above 65536 chunks and with [`FormatError::MetadataTooLarge`] for a MIME
	/// type over 128 bytes.
	pub fn try_new(
		bucket_id: u64,
		total_size: u64,
		chunk_hashes: Vec<H256>,
		mime_type: &str,
	) -> Result<Self, FormatError> {
		if chunk_hashes.len() > MAX_FILE_CHUNKS {
			return Err(FormatError::ContentTooLarge);
		}
		let mime_type = if mime_type.is_empty() { DEFAULT_MIME_TYPE } else { mime_type };
		if mime_type.len() > MAX_MIME_TYPE_LEN {
			return Err(FormatError::MetadataTooLarge);
		}
		let chunks = (0u32..).zip(chunk_hashes).map(|(sequence, cid)| FileChunk { cid, sequence });
		Ok(Self {
			bucket_id,
			mime_type: mime_type.as_bytes().to_vec(),
			total_size,
			chunks: chunks.collect(),
			encryption_params: Vec::new(),
			user_metadata: Vec::new(),
		})
	}

	/// Data root of the content: the Merkle root over the chunk hashes, which
	/// is [`compute_cid`] of the content.
	pub fn content_root(&self) -> H256 {
		let leaves: Vec<H256> = self.chunks.iter().map(|chunk| chunk.cid).collect();
		merkle_root(&leaves)
	}

	/// Check the rules SCALE decoding does not: the bounds, one chunk per
	/// [`CHUNK_SIZE`] of `total_size`, each chunk's `sequence` equal to its
	/// index, and `user_metadata` sorted by key with unique keys.
	pub fn validate(&self) -> Result<(), FormatError> {
		let within_bounds = self.mime_type.len() <= MAX_MIME_TYPE_LEN &&
			self.chunks.len() <= MAX_FILE_CHUNKS &&
			self.encryption_params.len() <= MAX_ENCRYPTION_PARAMS_LEN &&
			self.user_metadata.len() <= MAX_METADATA_ENTRIES &&
			self.user_metadata.iter().all(|entry| {
				entry.key.len() <= MAX_METADATA_KEY_LEN &&
					entry.value.len() <= MAX_METADATA_VALUE_LEN
			});
		let sorted = self.user_metadata.windows(2).all(|pair| pair[0].key < pair[1].key);
		let expected_chunks = self.total_size.div_ceil(CHUNK_SIZE as u64);
		let sequenced = (0u32..).zip(&self.chunks).all(|(index, chunk)| chunk.sequence == index);
		if within_bounds && sorted && self.chunks.len() as u64 == expected_chunks && sequenced {
			Ok(())
		} else {
			Err(FormatError::InvalidManifest)
		}
	}

	/// The blob of this manifest: the header, then the SCALE encoding.
	pub fn to_blob(&self) -> Vec<u8> {
		to_blob(self)
	}

	/// Decode a blob written by [`Self::to_blob`].
	pub fn from_blob(bytes: &[u8]) -> Result<Self, FormatError> {
		from_blob(bytes)
	}

	/// The largest blob a file manifest can have.
	pub fn max_blob_len() -> u64 {
		let body = 8 +
			list_len(MAX_MIME_TYPE_LEN, 1) +
			8 + list_len(MAX_FILE_CHUNKS, 32 + 4) +
			list_len(MAX_ENCRYPTION_PARAMS_LEN, 1) +
			max_metadata_len();
		(HEADER_LEN + body) as u64
	}
}

/// Why a node or manifest breaks the format.
#[derive(Debug, Clone, PartialEq, Eq, derive_more::Display, derive_more::Error)]
#[must_use]
pub enum FormatError {
	/// An entry name is empty, over 256 bytes, not UTF-8, contains `/`, or is
	/// `.` or `..`.
	#[display("invalid entry name")]
	InvalidEntryName,
	/// A directory node breaks a bound, has unsorted or duplicate child names,
	/// a directory entry with a size, or metadata.
	#[display("invalid directory node")]
	InvalidDirectory,
	/// A file manifest breaks a bound, its chunks do not match its size, or its
	/// metadata is not sorted by unique key.
	#[display("invalid file manifest")]
	InvalidManifest,
	/// The directory already has 1024 children.
	#[display("directory is full")]
	DirectoryFull,
	/// The content has more than 65536 chunks (16 GiB).
	#[display("content is too large")]
	ContentTooLarge,
	/// The MIME type is over 128 bytes.
	#[display("file metadata exceeds a size bound")]
	MetadataTooLarge,
	/// The bytes are not exactly a blob of this format.
	#[display("not a file tree blob")]
	NotAFormatBlob,
	/// The blob has a format version this code does not read.
	#[display("unsupported format version {_0}")]
	UnsupportedVersion(#[error(not(source))] u8),
}

/// CID of a blob: the Merkle root over the leaf hashes of its 256 KiB chunks.
/// A blob of at most 256 KiB has the leaf hash of the blob as its CID. Empty
/// data has no chunks, so its CID is the zero hash and no blob exists for it.
pub fn compute_cid(data: &[u8]) -> H256 {
	let hashes: Vec<H256> = data.chunks(CHUNK_SIZE).map(hash_leaf).collect();
	merkle_root(&hashes)
}

/// Check an entry name: 1 to 256 bytes of UTF-8, no `/`, not `.` or `..`.
pub fn validate_entry_name(name: &[u8]) -> Result<(), FormatError> {
	let valid = !name.is_empty() &&
		name.len() <= MAX_ENTRY_NAME_LEN &&
		core::str::from_utf8(name).is_ok() &&
		!name.contains(&b'/') &&
		name != b"." &&
		name != b"..";
	if valid { Ok(()) } else { Err(FormatError::InvalidEntryName) }
}

fn to_blob(value: &impl Encode) -> Vec<u8> {
	let mut bytes = Vec::with_capacity(HEADER_LEN + value.size_hint());
	bytes.extend(FORMAT_MAGIC);
	bytes.push(FORMAT_VERSION);
	value.encode_to(&mut bytes);
	bytes
}

fn from_blob<T: Decode>(bytes: &[u8]) -> Result<T, FormatError> {
	let (header, mut body) =
		bytes.split_at_checked(HEADER_LEN).ok_or(FormatError::NotAFormatBlob)?;
	if header[..4] != FORMAT_MAGIC {
		return Err(FormatError::NotAFormatBlob);
	}
	if header[4] != FORMAT_VERSION {
		return Err(FormatError::UnsupportedVersion(header[4]));
	}
	T::decode_all(&mut body).map_err(|_| FormatError::NotAFormatBlob)
}

fn compact_len(count: usize) -> usize {
	Compact::<u32>::compact_len(&u32::try_from(count).expect("format bounds fit in u32"))
}

/// The largest encoding of a list of at most `max` items of `item_len` bytes.
fn list_len(max: usize, item_len: usize) -> usize {
	compact_len(max) + max * item_len
}

fn max_metadata_len() -> usize {
	let entry = list_len(MAX_METADATA_KEY_LEN, 1) + list_len(MAX_METADATA_VALUE_LEN, 1);
	list_len(MAX_METADATA_ENTRIES, entry)
}
