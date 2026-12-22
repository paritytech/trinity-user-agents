use super::ChainSource;

#[test]
fn custom_chains_can_disable_statement_gossip() {
	for (source, expected) in [
		(ChainSource::light_client("{}").build(), true),
		(ChainSource::light_client("{}").statement_protocol(false).build(), false),
	] {
		match source {
			ChainSource::LightClient { statement_protocol, .. } => {
				assert_eq!(statement_protocol, expected);
			},
			#[cfg(feature = "ws")]
			ChainSource::RpcNode { .. } => panic!("expected a LightClient source"),
		}
	}
}

#[test]
fn builder_sets_database() {
	let source = ChainSource::light_client("{}").database("db").build();
	let database_content = match source {
		ChainSource::LightClient { database_content, .. } => database_content,
		#[cfg(feature = "ws")]
		ChainSource::RpcNode { .. } => panic!("expected a LightClient source"),
	};
	assert_eq!(database_content.as_deref(), Some("db"));
}
