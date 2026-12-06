//! Per-chain backend configuration.

/// Where a chain's JSON-RPC service comes from.
///
/// Registered per genesis hash on a
/// [`EmbeddedChainProviderBuilder`](crate::EmbeddedChainProviderBuilder).
#[derive(Debug, Clone)]
pub enum ChainSource {
	/// Remote JSON-RPC node reached over `ws://` or `wss://`.
	#[cfg(feature = "ws")]
	#[non_exhaustive]
	RpcNode {
		/// WebSocket endpoint of the node.
		url: url::Url,
	},

	/// Embedded smoldot light client.
	#[cfg(feature = "smoldot")]
	#[non_exhaustive]
	LightClient {
		/// JSON chain specification of the target chain.
		specification: std::borrow::Cow<'static, str>,
		/// Warm-start database blob previously returned by the
		/// `chainHead_unstable_finalizedDatabase` JSON-RPC function. Invalid
		/// blobs are silently ignored by smoldot.
		database_content: Option<String>,
		/// Whether the statement-store networking protocol is enabled.
		statement_protocol: bool,
	},
}

/// What a connect to one chain needs: the chain's own source and, for a
/// light-client parachain, its relay's genesis hash and source.
pub struct ResolvedChain {
	/// The chain's own source.
	pub source: ChainSource,
	/// The relay the chain syncs through.
	#[cfg(feature = "smoldot")]
	pub relay: Option<([u8; 32], ChainSource)>,
	/// The bundled network and service the chain was resolved from, when the
	/// catalog answered for it.
	#[cfg(feature = "networks")]
	pub catalog_service: Option<(&'static str, &'static str)>,
}

impl ChainSource {
	/// Remote JSON-RPC node backend.
	#[cfg(feature = "ws")]
	pub fn rpc_node(url: url::Url) -> Self {
		ChainSource::RpcNode { url }
	}

	/// Start configuring an embedded light-client backend for `specification`;
	/// finish with [`LightClientBuilder::build`]. A `ChainSource` is per-chain
	/// transport config — a parachain's relay is provider topology, kept apart.
	#[cfg(feature = "smoldot")]
	pub fn light_client(
		specification: impl Into<std::borrow::Cow<'static, str>>,
	) -> LightClientBuilder {
		LightClientBuilder {
			specification: specification.into(),
			database_content: None,
			statement_protocol: true,
		}
	}
}

/// Builder for a [`ChainSource::LightClient`].
///
/// The statement-store protocol is enabled unless the host disables it.
#[cfg(feature = "smoldot")]
#[derive(Clone)]
pub struct LightClientBuilder {
	specification: std::borrow::Cow<'static, str>,
	database_content: Option<String>,
	statement_protocol: bool,
}

#[cfg(feature = "smoldot")]
impl LightClientBuilder {
	/// Attach a database blob previously returned by the
	/// `chainHead_unstable_finalizedDatabase` JSON-RPC function. Invalid blobs
	/// are silently ignored by smoldot.
	pub fn database(mut self, database: impl Into<String>) -> Self {
		self.database_content = Some(database.into());
		self
	}

	/// Set whether the chain gossips statements, starting with its first connection.
	pub fn statement_protocol(mut self, enabled: bool) -> Self {
		self.statement_protocol = enabled;
		self
	}

	/// Finish, producing a [`ChainSource::LightClient`].
	pub fn build(self) -> ChainSource {
		ChainSource::LightClient {
			specification: self.specification,
			database_content: self.database_content,
			statement_protocol: self.statement_protocol,
		}
	}
}

#[cfg(feature = "smoldot")]
impl From<LightClientBuilder> for ChainSource {
	fn from(builder: LightClientBuilder) -> Self {
		builder.build()
	}
}

// Without the `ws` backend `ChainSource` has a single variant, so the let-else
// destructuring below is irrefutable there (e.g. the iOS build).
#[cfg(all(test, feature = "smoldot"))]
mod tests;
