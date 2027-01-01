use serde::{Deserialize, Serialize};
use std::ops::{Add, Mul, Sub};

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
    pub fn length_squared(self) -> f32 {
        self.x * self.x + self.y * self.y + self.z * self.z
    }
    /// GDLE Position::get_offset with the verified retail terrain metric.
    /// EnvCells use their block's frame. Block X and Y are independent bytes,
    /// and Z is already an elevation. This comparison never admits a position.
    pub fn retail_offset_to(self, from_cell: u32, to_cell: u32, to_position: Self) -> Self {
        const BLOCK: f32 = 8.0 * 24.0;
        let x = (to_cell >> 24) as i32 - (from_cell >> 24) as i32;
        let y = ((to_cell >> 16) & 255) as i32 - ((from_cell >> 16) & 255) as i32;
        Self::new(x as f32 * BLOCK, y as f32 * BLOCK, 0.0) + to_position - self
    }
    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }
    pub fn horizontal_clamped(self) -> Self {
        let length = self.x.hypot(self.y);
        let divisor = length.max(1.0);
        Self::new(self.x / divisor, self.y / divisor, 0.0)
    }
    pub fn component(self, index: usize) -> f32 {
        match index {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }
}

impl Add for Vec3 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}
impl Sub for Vec3 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}
impl Mul<f32> for Vec3 {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}
