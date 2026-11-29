//! Core value types shared by the typed views.

/// A Havok `hkQsTransform`: translation, rotation (quaternion
/// x, y, z, w) and scale, each a 4-component vector whose 4th
/// component is padding for the vector types (for the quaternion
/// the 4th component is w). Serialized as 48 bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QsTransform {
    pub translation: [f32; 4],
    pub rotation: [f32; 4],
    pub scale: [f32; 4],
}

impl QsTransform {
    pub const SERIALIZED_SIZE: u32 = 48;

    pub fn identity() -> Self {
        QsTransform {
            translation: [0.0, 0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0, 0.0],
        }
    }

    /// Translation length (xyz) — the bone-length invariant the
    /// sampler self-checks use: for a non-root bone this must stay
    /// (near-)constant across an entire clip.
    pub fn translation_length(&self) -> f32 {
        let t = &self.translation;
        (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt()
    }

    /// Rotation quaternion norm; a correctly dequantized rotation
    /// is unit length.
    pub fn rotation_norm(&self) -> f32 {
        let q = &self.rotation;
        (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt()
    }
}
