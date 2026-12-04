//! Versioned wrappers for [`RemoteStorage`](crate::api::RemoteStorage) methods.

use crate::v01;

truapi_macros::versioned_type! {
	pub enum RemoteStorageStoreRequest { V1 => v01::RemoteStorageStoreRequest }
	pub enum RemoteStorageStoreItem { V1 => v01::RemoteStorageStoreItem }
	pub enum RemoteStorageStoreError { V1 => v01::RemoteStorageStoreError }
	pub enum RemoteStorageStoreChunkRequest { V1 => v01::RemoteStorageStoreChunkRequest }
	pub enum RemoteStorageStoreChunkResponse { V1 }
	pub enum RemoteStorageStoreChunkError { V1 => v01::RemoteStorageStoreChunkError }
	pub enum RemoteStorageReadRequest { V1 => v01::RemoteStorageReadRequest }
	pub enum RemoteStorageReadItem { V1 => v01::RemoteStorageReadItem }
	pub enum RemoteStorageReadError { V1 => v01::RemoteStorageReadError }
	pub enum RemoteStorageDescribeRequest { V1 => v01::RemoteStorageDescribeRequest }
	pub enum RemoteStorageDescribeResponse { V1 => v01::RemoteStorageEntry }
	pub enum RemoteStorageDescribeError { V1 => v01::RemoteStorageDescribeError }
	pub enum RemoteStorageListRequest { V1 => v01::RemoteStorageListRequest }
	pub enum RemoteStorageListResponse { V1 => v01::RemoteStorageListResponse }
	pub enum RemoteStorageListError { V1 => v01::RemoteStorageListError }
	pub enum RemoteStorageRemoveRequest { V1 => v01::RemoteStorageRemoveRequest }
	pub enum RemoteStorageRemoveResponse { V1 }
	pub enum RemoteStorageRemoveError { V1 => v01::RemoteStorageRemoveError }
	pub enum RemoteStorageMoveRequest { V1 => v01::RemoteStorageMoveRequest }
	pub enum RemoteStorageMoveResponse { V1 }
	pub enum RemoteStorageMoveError { V1 => v01::RemoteStorageMoveError }
	pub enum RemoteStorageGetPlanRequest { V1 }
	pub enum RemoteStorageGetPlanResponse { V1 => Option<v01::RemoteStoragePlan> }
	pub enum RemoteStorageGetPlanError { V1 => v01::GenericError }
	pub enum RemoteStorageQuotePlanRequest { V1 => v01::RemoteStorageQuotePlanRequest }
	pub enum RemoteStorageQuotePlanResponse { V1 => v01::RemoteStorageQuote }
	pub enum RemoteStorageQuotePlanError { V1 => v01::RemoteStorageQuotePlanError }
	pub enum RemoteStorageSetPlanRequest { V1 => v01::RemoteStorageSetPlanRequest }
	pub enum RemoteStorageSetPlanResponse { V1 => v01::RemoteStorageSetPlanResponse }
	pub enum RemoteStorageSetPlanError { V1 => v01::RemoteStorageSetPlanError }
}
