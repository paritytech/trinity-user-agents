use super::*;
use crate::platform::PlatformParam;

fn named(name: &str) -> TypeRef {
	TypeRef::Named { name: name.to_string(), args: Vec::new() }
}

#[test]
fn local_codec_imports_external_alias_as_runtime_value() {
	let definition = PlatformDefinition {
		traits: Vec::new(),
		types: vec![TypeDef {
			name: "SessionUiInfo".to_string(),
			module_path: vec!["truapi".to_string(), "platform".to_string()],
			generic_params: Vec::new(),
			kind: TypeDefKind::Struct(vec![FieldDef {
				name: "public_key".to_string(),
				type_ref: named("Bytes32"),
				docs: None,
			}]),
			docs: None,
		}],
		super_trait: None,
		optional_super_trait: None,
	};
	let local_codec_types = ["SessionUiInfo".to_string()].into_iter().collect();

	let output =
		emit_host_callbacks(&definition, &local_codec_types).expect("host callbacks should render");

	assert!(
		output.contains("import {\n  Bytes32,\n} from \"@parity/truapi\";"),
		"external aliases used by a local codec must be runtime imports: {output}"
	);
	assert!(!output.contains("import type {\n  Bytes32,"));
	assert!(output.contains("S.Struct({publicKey: Bytes32})"));
}

fn platform_with_method(method: PlatformMethod) -> PlatformDefinition {
	PlatformDefinition {
		traits: vec![PlatformTrait {
			name: "Features".to_string(),
			docs: None,
			methods: vec![method],
		}],
		types: Vec::new(),
		super_trait: None,
		optional_super_trait: None,
	}
}

fn method_with_return(ok: TypeRef) -> PlatformMethod {
	PlatformMethod {
		name: "feature_supported".to_string(),
		docs: None,
		params: vec![PlatformParam {
			name: "request".to_string(),
			type_ref: named("HostFeatureSupportedRequest"),
			borrowed: false,
		}],
		return_shape: PlatformReturn {
			is_async: true,
			inner: PlatformInner::Result { ok, err: named("GenericError") },
		},
		has_default: false,
	}
}

fn method_with_param(param: TypeRef) -> PlatformMethod {
	PlatformMethod {
		name: "feature_supported".to_string(),
		docs: None,
		params: vec![PlatformParam {
			name: "request".to_string(),
			type_ref: param,
			borrowed: false,
		}],
		return_shape: PlatformReturn {
			is_async: true,
			inner: PlatformInner::Result {
				ok: named("HostFeatureSupportedResponse"),
				err: named("GenericError"),
			},
		},
		has_default: false,
	}
}

fn assert_preserves_compound_type(method: PlatformMethod, expected: &str) {
	let output = emit_host_adapter(&platform_with_method(method)).unwrap();
	assert!(output.contains(expected), "{output}");
	assert!(
		!output.contains(".enc(") && !output.contains(".dec("),
		"typed values must not be encoded by the host transport"
	);
}

#[test]
fn host_adapter_preserves_compound_return_shapes() {
	let codec = named("HostFeatureSupportedResponse");
	assert_preserves_compound_type(
		method_with_return(TypeRef::Vec(Box::new(codec.clone()))),
		"Promise<Array<HostFeatureSupportedResponse>>",
	);
	assert_preserves_compound_type(
		method_with_return(TypeRef::Option(Box::new(codec.clone()))),
		"Promise<HostFeatureSupportedResponse | undefined>",
	);
	assert_preserves_compound_type(
		method_with_return(TypeRef::Tuple(vec![codec])),
		"Promise<[HostFeatureSupportedResponse]>",
	);
}

#[test]
fn host_adapter_preserves_compound_param_shapes() {
	let codec = named("HostFeatureSupportedRequest");
	assert_preserves_compound_type(
		method_with_param(TypeRef::Vec(Box::new(codec.clone()))),
		"request: Array<HostFeatureSupportedRequest>",
	);
	assert_preserves_compound_type(
		method_with_param(TypeRef::Option(Box::new(codec.clone()))),
		"request: HostFeatureSupportedRequest | undefined",
	);
	assert_preserves_compound_type(
		method_with_param(TypeRef::Tuple(vec![codec])),
		"request: [HostFeatureSupportedRequest]",
	);
}

#[test]
fn host_callbacks_preserve_the_latest_registration_status() {
	let status = "ChatRoomRegistrationStatus";
	let mut method = method_with_return(named(status));
	method.name = "create_chat_room".into();
	method.params.clear();
	let platform = platform_with_method(method);
	let directory = tempfile::tempdir().unwrap();
	let output = directory.path().to_str().unwrap();
	generate(&platform, output, output).unwrap();
	let adapter = fs::read_to_string(directory.path().join("host-callbacks-adapter.ts")).unwrap();
	assert!(adapter.contains("Promise<ChatRoomRegistrationStatus>"), "{adapter}");
	assert!(adapter.contains("await callbacks.features.createChatRoom()"), "{adapter}");
}
