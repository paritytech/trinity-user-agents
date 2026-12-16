//! Versioned wrappers for [`Honour`](crate::api::Honour) methods.

use crate::v01;

truapi_macros::versioned_type! {
	pub enum HostHonourVoteRequest { V1 => v01::HostHonourVoteRequest }
	pub enum HostHonourVoteResponse { V1 }
	pub enum HostHonourVoteError { V1 => v01::HostHonourVoteError }
	pub enum HostHonourClearRequest { V1 => v01::HostHonourClearRequest }
	pub enum HostHonourClearResponse { V1 }
	pub enum HostHonourClearError { V1 => v01::HostHonourClearError }
	pub enum HostHonourStatusSubscribeRequest { V1 => v01::HostHonourStatusSubscribeRequest }
	pub enum HostHonourStatusSubscribeItem { V1 => v01::HostHonourStatusSubscribeItem }
	pub enum HostHonourStatusSubscribeError { V1 => v01::HostHonourStatusSubscribeError }
}
