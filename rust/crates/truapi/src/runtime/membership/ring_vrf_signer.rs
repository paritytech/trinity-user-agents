//! The ring-VRF key a member proves with.

/// A member's public ring-VRF key, as a ring lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RingVrfPublicKey(pub [u8; 32]);
