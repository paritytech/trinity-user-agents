use parity_scale_codec::{DecodeLimit, Encode};
use serde::Deserialize;
use truapi::latest;

/// Rejection of a card face, read from its declared JSON or from the bytes a
/// host kept.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum NativeRendererError {
	/// The text is not a renderer tree in the shape the protocol describes.
	#[error("{reason}")]
	Malformed {
		/// Why the text could not be read.
		reason: String,
	},
	/// The tree nests deeper than any host will draw.
	#[error("renderer tree nests deeper than {limit} levels")]
	TooDeep {
		/// Largest accepted nesting.
		limit: u32,
	},
	/// The thread faces are read on could not be started, so the face was not
	/// read at all. Reading it again may succeed.
	#[error("face reader could not start: {reason}")]
	ReaderUnavailable {
		/// Why the thread could not be started.
		reason: String,
	},
}

/// Largest nesting a face may carry, counted as the core's decoder counts it:
/// each list of children, layers or arguments is one level. It matches the
/// renderer subscription. A host with a shallower bound would draw a live face
/// it could not read back.
pub const MAX_FACE_DEPTH: u32 = 64;

/// Bracket nesting a face of [`MAX_FACE_DEPTH`] levels can reach. One
/// level spends a few brackets on its object, its value and its children, so
/// this is generous on purpose: it bounds how far the reader recurses, while
/// `MAX_FACE_DEPTH` is what actually decides whether a face is drawable.
const MAX_FACE_JSON_NESTING: u32 = MAX_FACE_DEPTH * 8;

/// Stack the face reader runs on. A face at [`MAX_FACE_JSON_NESTING`] needs
/// more than the threads hosts read previews on carry, 512 KiB on an iOS
/// secondary thread and about 1 MiB on Android, so the reader brings its own.
const FACE_READER_STACK_BYTES: usize = 8 * 1024 * 1024;

/// Read a product-declared card face: a `RendererNode` tree in the JSON shape
/// the generated TypeScript client describes.
///
/// Hosts call this rather than parsing the shape themselves. It is a protocol
/// format, so a host that reads it its own way disagrees with the other hosts
/// about which faces are drawable, and about how deep one may nest.
#[uniffi::export]
pub fn parse_renderer_node_json(json: String) -> Result<latest::RendererNode, NativeRendererError> {
	read_face_on_stack(json, FACE_READER_STACK_BYTES)
}

/// [`parse_renderer_node_json`] on a thread of its own carrying `stack_bytes`.
fn read_face_on_stack(
	json: String,
	stack_bytes: usize,
) -> Result<latest::RendererNode, NativeRendererError> {
	std::thread::Builder::new()
		.name("truapi-face-reader".to_string())
		.stack_size(stack_bytes)
		.spawn(move || read_renderer_node_json(&json))
		.map_err(|error| NativeRendererError::ReaderUnavailable { reason: error.to_string() })?
		.join()
		.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// [`parse_renderer_node_json`] on the calling thread, which must carry
/// [`FACE_READER_STACK_BYTES`].
fn read_renderer_node_json(json: &str) -> Result<latest::RendererNode, NativeRendererError> {
	// Bounded before it is parsed, not after: serde_json recurses as it reads,
	// so a tree built to exhaust the stack would do so before any check on the
	// value it produced. Counting brackets needs no recursion at all.
	if json_nesting_exceeds(json, MAX_FACE_JSON_NESTING) {
		return Err(NativeRendererError::TooDeep { limit: MAX_FACE_DEPTH });
	}

	// With the text bounded above, the reader's own limit would only impose a
	// second, stricter bound in JSON levels rather than in decoder levels.
	let mut reader = serde_json::Deserializer::from_str(json);
	reader.disable_recursion_limit();
	let node = latest::RendererNode::deserialize(&mut reader)
		.map_err(|error| NativeRendererError::Malformed { reason: error.to_string() })?;

	// Read back the way a kept face is, so the reader accepts exactly what the
	// store and the renderer subscription accept.
	let mut node = latest::RendererNode::decode_all_with_depth_limit(
		MAX_FACE_DEPTH,
		&mut node.encode().as_slice(),
	)
	.map_err(|_| NativeRendererError::TooDeep { limit: MAX_FACE_DEPTH })?;
	node.clear_refused_inline_images();
	Ok(node)
}

/// Whether `json` nests deeper than `limit` braces or brackets, ignoring the
/// ones inside strings. Iterative, so measuring a hostile tree costs no stack.
fn json_nesting_exceeds(json: &str, limit: u32) -> bool {
	let (mut depth, mut in_string, mut escaped) = (0u32, false, false);

	for byte in json.bytes() {
		if in_string {
			match byte {
				_ if escaped => escaped = false,
				b'\\' => escaped = true,
				b'"' => in_string = false,
				_ => {},
			}
			continue;
		}

		match byte {
			b'"' => in_string = true,
			b'{' | b'[' => {
				depth += 1;
				if depth > limit {
					return true;
				}
			},
			b'}' | b']' => depth = depth.saturating_sub(1),
			_ => {},
		}
	}

	false
}

#[cfg(test)]
mod tests;
