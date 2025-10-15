use std::ops::{Add, AddAssign, Div, Mul, Sub};

use crate::{Point2, Point3, Vec2, Vec3};

/// 向量空间的抽象，用于复用二维和三维向量的运算逻辑。
pub trait CurveVector:
    Copy
    + Default
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<f32, Output = Self>
    + Div<f32, Output = Self>
    + AddAssign
{
    /// 返回向量长度。
    fn length(self) -> f32;
}

impl CurveVector for Vec2 {
    fn length(self) -> f32 {
        Vec2::length(self)
    }
}

impl CurveVector for Vec3 {
    fn length(self) -> f32 {
        Vec3::length(self)
    }
}

/// 曲线上的点抽象，提供与向量互转的能力。
pub trait CurvePoint: Copy + Default {
    type Vector: CurveVector;

    fn to_vec(self) -> Self::Vector;
    fn from_vec(vector: Self::Vector) -> Self;
    fn distance(self, other: Self) -> f32;
}

impl CurvePoint for Point2 {
    type Vector = Vec2;

    fn to_vec(self) -> Self::Vector {
        Vec2::from(self)
    }

    fn from_vec(vector: Self::Vector) -> Self {
        Point2::from(vector)
    }

    fn distance(self, other: Self) -> f32 {
        Point2::distance(self, other)
    }
}

impl CurvePoint for Point3 {
    type Vector = Vec3;

    fn to_vec(self) -> Self::Vector {
        Vec3::from(self)
    }

    fn from_vec(vector: Self::Vector) -> Self {
        Point3::from(vector)
    }

    fn distance(self, other: Self) -> f32 {
        Point3::distance(self, other)
    }
}

pub trait Curve<P: CurvePoint> {
    fn point_at(&self, t: f32) -> P;
    fn tangent_at(&self, t: f32) -> P::Vector;

    fn length(&self, steps: usize) -> f32 {
        let mut len = 0.0;
        let mut prev = self.point_at(0.0);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let p = self.point_at(t);
            len += prev.distance(p);
            prev = p;
        }
        len
    }
}
