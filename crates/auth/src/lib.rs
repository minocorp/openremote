#![forbid(unsafe_code)]

mod access;
mod approval;
mod approved;
mod biometric;
mod der;
mod error;
mod fingerprint;
mod hint;
mod identity;
mod peer;
mod role;
mod take_over;

pub use access::{Access, CAPABILITY, allow};
pub use approval::{
    ApprovalAction, ApprovalEvent, ApprovalOutcome, Approvals, DeviceRequest, PendingApproval, approval_code,
};
pub use approved::{ApprovedDevice, ApprovedDevices};
pub use biometric::{BiometricError, BiometricKey, SignFuture, verify_biometric};
pub use error::AuthError;
pub use fingerprint::Fingerprint;
pub use hint::{DenyHint, deny_hint};
pub use identity::{PinCheck, TlsIdentity, certificate_fingerprint, check_pin, generate_tls_identity};
pub use peer::{Peer, UserId};
pub use role::{Ability, Role, session_role};
pub use take_over::can_take_over;
