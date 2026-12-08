use super::*;

fn named(name: &str) -> TypeRef {
	TypeRef::Named { name: name.to_string(), args: Vec::new() }
}

fn codec_types() -> BTreeSet<String> {
	["GenericError", "HostFeatureSupportedRequest", "HostFeatureSupportedResponse"]
		.into_iter()
		.map(str::to_string)
		.collect()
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

fn assert_rejects_compound_codec(method: PlatformMethod, expected: &str) {
	let definition = platform_with_method(method);
	let err = emit_wasm_adapter(&definition, &codec_types(), &BTreeSet::new())
		.expect_err("compound codec boundary should fail codegen")
		.to_string();
	assert!(err.contains("unsupported compound codec type"), "unexpected error: {err}");
	assert!(err.contains(expected), "unexpected error: {err}");
}

#[test]
fn wasm_adapter_encodes_vector_results_without_framing_byte_buffers() {
	let cases = [
		(named("HostFeatureSupportedResponse"), Some("S.Vector(HostFeatureSupportedResponse)")),
		(TypeRef::Primitive("str".into()), Some("S.Vector(S.str)")),
		(
			TypeRef::Array(Box::new(TypeRef::Primitive("u8".into())), 32),
			Some("S.Vector(S.Bytes(32))"),
		),
		(TypeRef::Primitive("u8".into()), None),
	];
	for (element, expected_codec) in cases {
		let definition = platform_with_method(method_with_return(TypeRef::Vec(Box::new(element))));
		let output = emit_wasm_adapter(&definition, &codec_types(), &BTreeSet::new()).unwrap();
		assert!(output.contains("featureSupported(request: Uint8Array): Promise<Uint8Array>"));
		if let Some(codec) = expected_codec {
			assert!(output.contains(&format!("const featureSupportedResultCodec = {codec};")));
			assert!(output.contains(
				"featureSupportedResultCodec.enc(await callbacks.features.featureSupported("
			));
		} else {
			assert!(!output.contains("featureSupportedResultCodec"));
			assert!(output.contains("=> await callbacks.features.featureSupported("));
		}
	}
}

#[test]
fn wasm_adapter_rejects_unsupported_compound_codec_return_shapes() {
	assert_rejects_compound_codec(
		method_with_return(TypeRef::Tuple(vec![named("HostFeatureSupportedResponse")])),
		"return value",
	);
}

#[test]
fn wasm_adapter_rejects_compound_codec_param_shapes() {
	assert_rejects_compound_codec(
		method_with_param(TypeRef::Tuple(vec![named("HostFeatureSupportedRequest")])),
		"parameter `request`",
	);
}

#[test]
fn wasm_adapter_encodes_optional_codec_results() {
	let response = TypeRef::Option(Box::new(named("HostFeatureSupportedResponse")));
	let definition = platform_with_method(method_with_return(response));
	let output = emit_wasm_adapter(&definition, &codec_types(), &BTreeSet::new()).unwrap();
	assert!(output.contains("value == null ? undefined : HostFeatureSupportedResponse.enc(value)"));
}

#[test]
fn wasm_adapter_decodes_optional_and_vector_codec_parameters() {
	for (shape, expected) in [
		(
			TypeRef::Vec(Box::new(named("HostFeatureSupportedRequest"))),
			"S.Vector(HostFeatureSupportedRequest).dec(request)",
		),
		(
			TypeRef::Option(Box::new(named("HostFeatureSupportedRequest"))),
			"request == null ? undefined : HostFeatureSupportedRequest.dec(request)",
		),
	] {
		let definition = platform_with_method(method_with_param(shape));
		let output = emit_wasm_adapter(&definition, &codec_types(), &BTreeSet::new()).unwrap();
		assert!(output.contains(expected), "{output}");
	}
}

#[test]
fn host_callbacks_encode_and_decode_the_latest_registration_status() {
	let status = "ChatRoomRegistrationStatus";
	let status_type = |version: u8, kind| TypeDef {
		name: format!("V{version:02}{status}"),
		module_path: vec!["truapi".into(), format!("v{version:02}"), "chat".into()],
		generic_params: Vec::new(),
		kind,
		docs: None,
	};
	let variants = ["New", "Exists"].map(|name| VariantDef {
		name: name.into(),
		fields: VariantFields::Unit,
		codec_index: None,
		docs: None,
	});
	let api = ApiDefinition {
		types: vec![
			status_type(2, TypeDefKind::Enum(variants.into())),
			status_type(1, TypeDefKind::Alias(TypeRef::Primitive("u8".into()))),
		],
		traits: Vec::new(),
		public_trait_order: Vec::new(),
		framework_types: Vec::new(),
	};
	let mut method = method_with_return(named(status));
	method.name = "create_chat_room".into();
	method.params.clear();
	let platform = platform_with_method(method);
	let directory = tempfile::tempdir().unwrap();
	let output = directory.path().to_str().unwrap();
	generate(&platform, &api, output, output).unwrap();
	let adapter = fs::read_to_string(directory.path().join("host-callbacks-adapter.ts")).unwrap();
	assert!(adapter.contains("ChatRoomRegistrationStatus.enc(await "), "{adapter}");
	let bridge = crate::rust::generate_wasm_bridge(&platform, &api).unwrap();
	assert!(bridge.contains("decode_bytes::<latest::ChatRoomRegistrationStatus>"), "{bridge}");
}

#[test]
fn media_event_bridge_keeps_the_product_and_runtime_scope() {
	use crate::platform::PlatformSuperTrait;

	let mut probe = method_with_return(TypeRef::Unit);
	probe.name = "media_backend_capabilities".into();
	probe.params.clear();
	let mut events = method_with_param(named("ProductContext"));
	events.name = "media_backend_events".into();
	events.params[0].name = "product".into();
	events.params[0].borrowed = true;
	events.params.push(PlatformParam {
		name: "runtime_id".into(),
		type_ref: TypeRef::Primitive("u64".into()),
		borrowed: false,
	});
	events.return_shape = PlatformReturn {
		is_async: false,
		inner: PlatformInner::Stream(TypeRef::Named {
			name: "Result".into(),
			args: vec![named("MediaBackendEvent"), named("GenericError")],
		}),
	};
	let local_names = BTreeSet::from(["ProductContext".into(), "MediaBackendEvent".into()]);
	let mut platform = platform_with_method(probe);
	platform.traits[0].name = "MediaPlatform".into();
	platform.traits[0].methods.push(events);
	platform.optional_super_trait = Some(PlatformSuperTrait {
		name: "OptionalPlatform".into(),
		composes: vec!["MediaPlatform".into()],
		docs: None,
	});
	platform.types = local_names
		.iter()
		.map(|name: &String| TypeDef {
			name: name.clone(),
			module_path: vec!["truapi".into(), "platform".into()],
			generic_params: Vec::new(),
			kind: TypeDefKind::Struct(vec![]),
			docs: None,
		})
		.collect();
	let api = ApiDefinition {
		types: vec![],
		traits: vec![],
		public_trait_order: vec![],
		framework_types: vec![],
	};

	let adapter = emit_wasm_adapter(&platform, &BTreeSet::new(), &local_names).unwrap();
	assert!(adapter.contains(
		"typeof media?.mediaBackendCapabilities === \"function\" && typeof media?.mediaBackendEvents === \"function\"",
	));
	assert!(adapter.contains(
		"driveResultStream(media.mediaBackendEvents(ProductContext.dec(product), runtimeId), (item) => sendItem(MediaBackendEvent.enc(item)), sendError, true)",
	));
	let worker = emit_worker_callbacks(&platform, &BTreeSet::new(), &local_names).unwrap();
	assert!(worker.contains(
		"bridge.startSubscription(\"mediaBackendEvents\", [product, runtimeId], sendItem, sendError)",
	));
	assert!(worker.contains(
		"args.length !== 2 || !(args[0] instanceof Uint8Array) || typeof args[1] !== \"bigint\"",
	));
	let bridge = crate::rust::generate_wasm_bridge(&platform, &api).unwrap();
	assert!(bridge.contains(
		"&[Uint8Array::from(product.encode().as_slice()).into(), js_sys::BigInt::from(runtime_id).into()]",
	));
	assert!(bridge.contains("invoke_js_media_subscription(\n            &self.bridge.media_backend_events,"));
	assert!(bridge.contains(".map_err(|_| \"media backend failure\".to_string())?"));
}
