//! dovah-hkx — clean-room reader for Havok binary tagfiles as shipped
//! in Skyrim SE (`hk_2010.2.0-r1` contents version).
//!
//! Layouts are recovered from the files themselves (the
//! `__classnames__` section and the fixup tables) plus public format
//! documentation for the handful of classes read here; no Havok SDK
//! material is used. See `docs/riverwood-animation-edi-handoff-draft.md`
//! for the feasibility record this crate implements.
//!
//! Minimal API:
//! - [`Packfile::from_bytes`] parses the container.
//! - [`container::AnimationContainer::find`] locates the animation
//!   container through the root container's variants.
//! - [`Skeleton::read`], [`AnimationBinding::read`] and
//!   [`SplineCompressedAnimation::read`] give typed views of the
//!   objects inside.
//! - [`SplineCompressedAnimation::sample`] evaluates a clip at a
//!   time in seconds, producing one local transform per transform
//!   track; [`AnimationBinding::bone_for_track`] maps tracks to
//!   skeleton bones.
//! - [`staticrec::parse_leading_static_records`] parses the
//!   proven per-track static-record grammar at the head of a
//!   block (see that module for the evidence record).
//! - [`block::decode_block`] walks a whole block — static
//!   records and dynamic channel chunks interleaved — and
//!   decodes every track's translation/rotation curves; the
//!   sampler evaluates them (see that module for the evidence
//!   record).

pub mod binding;
pub mod block;
pub mod container;
pub mod packfile;
pub mod sampler;
pub mod skeleton;
pub mod spline;
pub mod staticrec;
pub mod types;

pub use binding::AnimationBinding;
pub use packfile::Packfile;
pub use skeleton::Skeleton;
pub use spline::SplineCompressedAnimation;
pub use types::QsTransform;
