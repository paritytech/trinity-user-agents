//! The fixtures are written by `../fixtures/make_fixtures.py`, an encoder
//! that shares no code with the decoder under test. The hostile archives are
//! built here, by the small encoder at the end.

use super::*;

const DIRECTORY: &[u8] = include_bytes!("../fixtures/directory.car");
const UPLOADED: &[u8] = include_bytes!("../fixtures/uploaded.car");
const ESCAPE: &[u8] = include_bytes!("../fixtures/escape.car");

/// The roots `make_fixtures.py` prints the fixtures under.
fn root(hex: &str) -> Cid {
	Cid::parse(&hex::decode(hex).unwrap()).unwrap()
}

fn directory_root() -> Cid {
	root("017012206c189dfdcdb6a95b6165984ea0242239ba7afb00bea49680dd2c59959aa39bac")
}

fn uploaded_root() -> Cid {
	root("01701220c510502d889446bdb4347be92746a774a380474eb290c7a506cf344a7e8d39a6")
}

fn expected() -> BTreeMap<String, Vec<u8>> {
	BTreeMap::from([
		("index.js".to_string(), b"import { util } from \"./lib/util.js\";\nutil();\n".to_vec()),
		("lib/util.js".to_string(), b"export const util = () => 1;\n".to_vec()),
	])
}

#[test]
fn a_directory_archive_unpacks_every_file_with_its_chunks_in_order() {
	assert_eq!(unpack(DIRECTORY, &directory_root()).unwrap(), expected());
}

#[test]
fn an_uploaded_car_file_unpacks_the_directory_it_holds() {
	assert!(looks_like_car(UPLOADED));
	assert_eq!(unpack(UPLOADED, &uploaded_root()).unwrap(), expected());
}

#[test]
fn a_block_that_does_not_hash_to_its_cid_is_refused() {
	let mut tampered = DIRECTORY.to_vec();
	let at = tampered.windows(6).position(|window| window == b"util()").unwrap();
	tampered[at] = b'X';
	let error = unpack(&tampered, &directory_root()).unwrap_err();
	assert!(format!("{error:#}").contains("does not hash to its CID"), "{error:#}");
}

#[test]
fn an_entry_that_leaves_the_archive_is_refused() {
	let (escape_root, _) = header(ESCAPE).unwrap();
	let error = unpack(ESCAPE, &escape_root).unwrap_err();
	assert!(format!("{error:#}").contains("not a plain name"), "{error:#}");
}

#[test]
fn bytes_that_are_not_a_car_are_refused() {
	assert!(!looks_like_car(b"export default 1;\n"));
	assert!(unpack(b"export default 1;\n", &directory_root()).is_err());
}

#[test]
fn a_cid_round_trips_through_its_bytes_and_spells_as_a_gateway_names_it() {
	let bytes =
		hex::decode("01701220d6cba87a2adedb415a5834355121850794b12409fab588dbcb3f01c055be2445")
			.unwrap();
	let cid = Cid::parse(&bytes).unwrap();
	assert_eq!(cid.to_bytes(), bytes);
	assert_eq!(cid.to_base32(), "bafybeigwzouhukw63navuwbugvisdbihssysicp2wwenxsz7ahaflpreiu");
}

#[test]
fn a_cidv0_names_the_same_node_as_its_cidv1() {
	let digest = [7u8; 32];
	let v0 = [&[0x12, 0x20][..], &digest].concat();
	let v1 = [&[0x01, 0x70, 0x12, 0x20][..], &digest].concat();
	assert_eq!(Cid::parse(&v0).unwrap(), Cid::parse(&v1).unwrap());
}

// A gateway can serve any CAR whose blocks match their own CIDs: one rooted
// anywhere but the published CID is refused, and so never cached under it.
#[test]
fn a_car_rooted_elsewhere_than_the_published_cid_is_refused() {
	let error = unpack(DIRECTORY, &uploaded_root()).unwrap_err();
	assert!(format!("{error:#}").contains("the archive's root is"), "{error:#}");
}

// Directories that link the same child twice per level double what the
// archive unpacks to at every level, from a CAR of a few blocks.
#[test]
fn a_directory_linking_one_child_many_times_is_capped_in_bytes() {
	// 1 MiB, doubled over seven levels: 128 MiB.
	let car = doubling_car(&vec![7; 1 << 20], 7);
	let error = unpack(&car.bytes, &car.root).unwrap_err();
	assert!(format!("{error:#}").contains("unpacks to more than 64 MiB"), "{error:#}");
}

#[test]
fn a_directory_linking_one_child_many_times_is_capped_in_entries() {
	// One byte, doubled over fourteen levels: 16384 files of 16 KiB in all.
	let car = doubling_car(b"x", 14);
	let error = unpack(&car.bytes, &car.root).unwrap_err();
	assert!(format!("{error:#}").contains("more than 10000 entries"), "{error:#}");
}

#[test]
fn directories_nested_too_deep_are_refused() {
	let mut car = Car::default();
	let mut child = car.block(RAW, b"x".to_vec());
	for _ in 0..=MAX_DEPTH {
		child = car.block(DAG_PB, directory(&[("d", &child)]));
	}
	let bytes = car.finish(&child, Vec::new());
	let error = unpack(&bytes, &child).unwrap_err();
	assert!(format!("{error:#}").contains("nests deeper than"), "{error:#}");
}

// Under an unknown key the header can nest as deep as it is long; skipping
// that must not run the stack out.
#[test]
fn a_header_nested_deep_is_refused_without_overflowing_the_stack() {
	let mut car = Car::default();
	let leaf = car.block(RAW, b"x".to_vec());
	// `"x": [[[...]]]`, a million arrays deep, never closed.
	let deep = [&[0x61, b'x'][..], &[0x81; 1_000_000]].concat();
	let bytes = car.finish(&leaf, deep);
	let error = unpack(&bytes, &leaf).unwrap_err();
	assert!(format!("{error:#}").contains("cut short"), "{error:#}");
}

/// A CAR being written: its blocks, each by its CID's bytes.
#[derive(Default)]
struct Car {
	blocks: Vec<(Vec<u8>, Vec<u8>)>,
}

/// A CAR's bytes and the root it names.
struct Built {
	bytes: Vec<u8>,
	root: Cid,
}

impl Car {
	/// Add `data` as a block of `codec`, answering its CID.
	fn block(&mut self, codec: u64, data: Vec<u8>) -> Cid {
		let cid = Cid { codec, hash: SHA2_256, digest: Sha256::digest(&data).to_vec() };
		self.blocks.push((cid.to_bytes(), data));
		cid
	}

	/// The CARv1 rooted at `root`, its header map ending with `extra` as one
	/// more entry when it is not empty.
	fn finish(self, root: &Cid, extra: Vec<u8>) -> Vec<u8> {
		let root = [&[0][..], &root.to_bytes()].concat();
		let mut header = vec![if extra.is_empty() { 0xa2 } else { 0xa3 }];
		header.extend(b"\x65roots\x81\xd8\x2a\x58");
		header.push(root.len() as u8);
		header.extend(root);
		header.extend(b"\x67version\x01");
		header.extend(extra);
		let mut car = Vec::new();
		put_varint(&mut car, header.len() as u64);
		car.extend(header);
		for (cid, data) in self.blocks {
			put_varint(&mut car, (cid.len() + data.len()) as u64);
			car.extend(cid);
			car.extend(data);
		}
		car
	}
}

/// A CAR of `leaf` as a raw block under `levels` directories, each linking
/// the one below twice.
fn doubling_car(leaf: &[u8], levels: usize) -> Built {
	let mut car = Car::default();
	let mut child = car.block(RAW, leaf.to_vec());
	for _ in 0..levels {
		child = car.block(DAG_PB, directory(&[("a", &child), ("b", &child)]));
	}
	let bytes = car.finish(&child, Vec::new());
	Built { bytes, root: child }
}

/// A DAG-PB UnixFS directory of `entries`.
fn directory(entries: &[(&str, &Cid)]) -> Vec<u8> {
	let mut node = Vec::new();
	for (name, cid) in entries {
		let cid = cid.to_bytes();
		let mut link = vec![0x0a];
		put_varint(&mut link, cid.len() as u64);
		link.extend(cid);
		link.push(0x12);
		put_varint(&mut link, name.len() as u64);
		link.extend(name.as_bytes());
		node.push(0x12);
		put_varint(&mut node, link.len() as u64);
		node.extend(link);
	}
	// `Data`: a UnixFS message of type Directory.
	node.extend([0x0a, 0x02, 0x08, 0x01]);
	node
}
