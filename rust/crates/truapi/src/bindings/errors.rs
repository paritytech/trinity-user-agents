use truapi::latest;

use crate::platform::ChatFieldError;

/// Host rejection error returned by callback methods that map onto
/// [`truapi::latest::GenericError`].
///
/// [`uniffi::Error` is the value-style error mapping and only supports enums;
/// UniFFI's struct alternative is an `Arc`-backed object
/// error](https://mozilla.github.io/uniffi-rs/0.32/types/errors.html). Making the
/// canonical SCALE value an object would require Rust-owned handles and foreign
/// construction solely to carry one string. This local enum keeps the native
/// exception value-like without changing the canonical wire representation.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum HostRejection {
	/// Caller rejected the operation.
	#[error("{reason}")]
	Rejected {
		/// Human-readable rejection reason.
		reason: String,
	},
}

impl From<HostRejection> for latest::GenericError {
	fn from(err: HostRejection) -> Self {
		let HostRejection::Rejected { reason } = err;
		latest::GenericError { reason }
	}
}

/// Maps an undeclared foreign exception onto each error's own unknown
/// variant.
///
/// Foreign callbacks that throw an undeclared exception land here; without
/// these conversions UniFFI panics, which `panic = "abort"` turns into a
/// process abort. The host's own message is bounded before it is kept, so
/// every later line that renders this error, and the product it is returned
/// to, get a string that is already one line and already short. A conversion
/// added later carries that without being asked to.
///
/// The variant is named rather than written out, so take care adding a target
/// whose unknown variant is not the only one carrying a `reason`.
macro_rules! from_undeclared_host_error {
	($($target:ty => $variant:ident),+ $(,)?) => {
		$(
			impl From<::uniffi::UnexpectedUniFFICallbackError> for $target {
				fn from(err: ::uniffi::UnexpectedUniFFICallbackError) -> Self {
					::tracing::warn!(
						error = stringify!($target),
						reason = %$crate::logging::HostText::new(&err.reason),
						"host callback threw an undeclared error; reporting it as a rejection"
					);
					Self::$variant { reason: $crate::logging::bound_host_text(&err.reason) }
				}
			}
		)+
	};
}

from_undeclared_host_error! {
	HostRejection => Rejected,
	truapi::v01::HostLocalStorageReadError => Unknown,
	crate::latest::HostPaymentError => Unknown,
	crate::latest::HostPaymentTopUpError => Unknown,
	crate::latest::HostPaymentBalanceSubscribeError => Unknown,
	crate::latest::HostPaymentStatusSubscribeError => Unknown,
	crate::latest::HostPaymentTopUpStatusSubscribeError => Unknown,
	crate::latest::HostNavigateToError => Unknown,
	crate::latest::HostChatCreateRoomError => Unknown,
	crate::latest::HostPocketRemoveCardError => Unknown,
}

impl From<latest::GenericError> for HostRejection {
	fn from(err: latest::GenericError) -> Self {
		HostRejection::Rejected { reason: err.reason }
	}
}

/// Rejection of a product-supplied chat field, value-shaped for UniFFI.
///
/// [`ChatFieldError`] names its field with a `&'static str`, which has no
/// UniFFI representation, so the field name travels inside the message.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum NativeChatFieldError {
	/// The field was refused; `reason` names the field and why.
	#[error("{reason}")]
	Refused {
		/// Which field was refused, and why.
		reason: String,
	},
}

impl From<ChatFieldError> for NativeChatFieldError {
	fn from(err: ChatFieldError) -> Self {
		Self::Refused { reason: err.to_string() }
	}
}
