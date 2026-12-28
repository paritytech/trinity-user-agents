#![doc = include_str!("../README.md")]

mod canonical;
mod descriptor;
mod envelope;
mod error;
mod format;
mod ijson;
mod known;
mod pointer;
mod publish;
mod reader;
mod spec;
mod stack_reader;
#[cfg(feature = "js")]
mod wasm;
mod web_gateway;

pub use canonical::{canonical, content_hash};
pub use descriptor::{
	Asset, Block, Chain, Coinage, Descriptor, Fork, ForkSource, SERVICE_KINDS, Service, SpecFile,
	VERSION,
};
pub use envelope::{Document, Verified, open, public_key, sign};
pub use error::Error;
pub use known::{known_stack, known_stack_links};
pub use pointer::{DEFAULT_LINK_BASE, Pointer};
pub use publish::{PublishState, Rendered, render};
pub use reader::{Accepted, Fetched, Status, accept};
pub use spec::light_spec_genesis;
pub use stack_reader::{
	CurrentStack, FetchRequest, Refresh, Refreshed, Served, StackRead, StackReader,
};
pub use web_gateway::{WebGateway, WebPage};
