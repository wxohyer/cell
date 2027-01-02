//! 场景几何在世界瓦片和体素网格上的投影。

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Weak},
};

use anyhow::{Context, Result, ensure};

use super::volume_lighting::BrickBox;
use crate::library::{
    handles::{ColliderFrame, Source, SourceShape, SurfaceSample},
    options::Vec3,
};

#[derive(Clone, Copy)]
pub(super) struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub fn centered(center: Vec3, extent: Vec3) -> Self {
        Self {
            min: std::array::from_fn(|axis| center[axis] - extent[axis]),
            max: std::array::from_fn(|axis| center[axis] + extent[axis]),
        }
    }

    pub fn grow(self, margin: f32) -> Self {
        Self {
            min: self.min.map(|v| v - margin),
            max: self.max.map(|v| v + margin),
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|axis| self.min[axis].min(other.min[axis])),
            max: std::array::from_fn(|axis| self.max[axis].max(other.max[axis])),
        }
    }

    pub fn lattice(self, spacing: f32) -> BrickBox {
        BrickBox {
            min: self.min.map(|v| (v / spacing).floor() as i32),
            max: self.max.map(|v| (v / spacing).floor() as i32),
        }
    }

    pub fn collider(frame: &ColliderFrame, cell: f32) -> Self {
        match frame {
            ColliderFrame::Sphere { center, radius } => Self::centered(*center, [*radius; 3]),
            ColliderFrame::Ellipsoid {
                center,
                radii,
                axes,
            } => Self::centered(
                *center,
                // The projection radius on each world axis is the norm of
                // the corresponding row of R * diag(radii).
                std::array::from_fn(|axis| {
                    (0..3)
                        .map(|i| (axes[i][axis] * radii[i]).powi(2))
                        .sum::<f32>()
                        .sqrt()
                }),
            ),
            ColliderFrame::Box {
                center,
                half_extents,
                axes,
            } => Self::centered(
                *center,
                std::array::from_fn(|axis| {
                    (0..3).map(|i| axes[i][axis].abs() * half_extents[i]).sum()
                }),
            ),
            ColliderFrame::Mesh { origin, shape, .. } => Self {
                min: origin.map(|v| v as f32 * cell),
                max: std::array::from_fn(|axis| (origin[axis] as f32 + shape[axis] as f32) * cell),
            },
        }
    }
}

type Coverage = BTreeMap<[i32; 3], f32>;
pub(super) type TileObjectBins = [Vec<(u32, Option<BrickBox>)>; 3];

pub(super) struct UploadedTileLists {
    pub directory_version: u64,
    pub bins: TileObjectBins,
}

impl UploadedTileLists {
    pub fn matches(&self, directory_version: u64, bins: &TileObjectBins) -> bool {
        self.directory_version == directory_version && &self.bins == bins
    }
}

struct MeshEntry {
    samples: Weak<[SurfaceSample]>,
    bounds: Bounds,
    coverage: HashMap<(u32, u32), Coverage>,
}

#[derive(Default)]
pub(super) struct MeshRasterizer {
    meshes: HashMap<usize, MeshEntry>,
    visits: usize,
}

impl MeshRasterizer {
    pub fn begin_step(&mut self) {
        self.visits = 0;
        self.meshes
            .retain(|_, mesh| mesh.samples.strong_count() > 0);
    }

    fn mesh(&mut self, samples: &Arc<[SurfaceSample]>) -> Result<&mut MeshEntry> {
        ensure!(
            !samples.is_empty() && samples.len() <= 8192,
            "网格发射采样数量无效"
        );
        // 弱引用保留标识，不延长已经移除或变换的网格样本寿命。
        let key = Arc::as_ptr(samples).cast::<SurfaceSample>() as usize;
        if self.meshes.len() >= 128 && !self.meshes.contains_key(&key) {
            self.meshes.clear();
        }
        let mesh = self.meshes.entry(key).or_insert_with(|| {
            let mut bounds = Bounds::centered(samples[0].position, [0.0; 3]);
            for sample in samples.iter().skip(1) {
                bounds = bounds.union(Bounds::centered(sample.position, [0.0; 3]));
            }
            MeshEntry {
                samples: Arc::downgrade(samples),
                bounds,
                coverage: HashMap::new(),
            }
        });
        Ok(mesh)
    }

    pub fn bounds(&mut self, source: &Source) -> Result<Bounds> {
        match &source.shape {
            SourceShape::Sphere { radius } => {
                let current = Bounds::centered(source.position, [radius.max(0.03); 3]);
                if let Some(prev) = source.previous_position {
                    let prev_r = source.previous_radius.unwrap_or(*radius).max(0.03);
                    Ok(current.union(Bounds::centered(prev, [prev_r; 3])))
                } else {
                    Ok(current)
                }
            }
            SourceShape::Mesh { samples, .. } => Ok(self.mesh(samples)?.bounds),
        }
    }

    /// 相同的世界坐标样本和网格间距共享覆盖，即使发射率或输入速度改变。
    pub fn coverage(&mut self, source: &Source, cell: f32) -> Result<&Coverage> {
        let SourceShape::Mesh { area, samples, .. } = &source.shape else {
            anyhow::bail!("只有网格目标具有表面覆盖");
        };
        ensure!(area.is_finite() && *area > 0.0, "网格表面积无效");
        self.visits = self.visits.saturating_add(samples.len().saturating_mul(8));
        ensure!(
            self.visits <= 2_000_000,
            "网格发射和力场覆盖超出单步采样预算"
        );
        let mesh = self.mesh(samples)?;
        let key = (cell.to_bits(), area.to_bits());
        if mesh.coverage.len() == 2 && !mesh.coverage.contains_key(&key) {
            mesh.coverage.clear();
        }
        Ok(match mesh.coverage.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(rasterize(samples, *area, cell)?)
            }
        })
    }
}

/// 每个瓦片保存发射器、力场和碰撞体的索引范围。没有目标限制的力场共享同一段索引。
pub(super) fn tile_lists(
    coordinates: impl Iterator<Item = Option<[i32; 3]>>,
    slots: usize,
    groups: [&[(u32, Option<BrickBox>)]; 3],
) -> Result<Vec<u32>> {
    const MAX_WORDS: usize = 16_777_216;
    tile_lists_with_limit(coordinates, slots, groups, MAX_WORDS)
}

fn tile_lists_with_limit(
    coordinates: impl Iterator<Item = Option<[i32; 3]>>,
    slots: usize,
    groups: [&[(u32, Option<BrickBox>)]; 3],
    max_words: usize,
) -> Result<Vec<u32>> {
    let header_words = slots
        .checked_mul(8)
        .filter(|&words| words <= max_words)
        .context("瓦片对象表头超出单步预算")?;
    let mut data = vec![0; header_words];
    let mut global = [None; 3];
    for (kind, entries) in groups.iter().enumerate() {
        if entries.iter().all(|(_, bounds)| bounds.is_none()) {
            // 全局索引仅写入一次，但与每个瓦片的局部索引共用同一预算。
            ensure!(
                entries.len() <= max_words - data.len(),
                "瓦片对象索引超出单步预算"
            );
            global[kind] = Some([u32::try_from(data.len())?, u32::try_from(entries.len())?]);
            data.extend(entries.iter().map(|&(index, _)| index));
        }
    }
    for (slot, coordinate) in coordinates.enumerate() {
        ensure!(slot < slots, "瓦片坐标数量超过目录容量");
        let Some(coordinate) = coordinate else {
            continue;
        };
        for (kind, entries) in groups.iter().enumerate() {
            let range = if let Some(range) = global[kind] {
                range
            } else {
                let start = data.len();
                for &(index, bounds) in *entries {
                    if bounds.is_none_or(|bounds| {
                        (0..3).all(|axis| {
                            (bounds.min[axis]..=bounds.max[axis]).contains(&coordinate[axis])
                        })
                    }) {
                        ensure!(data.len() < max_words, "瓦片对象索引超出单步预算");
                        data.push(index);
                    }
                }
                [u32::try_from(start)?, u32::try_from(data.len() - start)?]
            };
            let offset = slot * 8 + kind * 2;
            data[offset..offset + 2].copy_from_slice(&range);
        }
    }
    Ok(data)
}

fn rasterize(samples: &[SurfaceSample], area: f32, cell: f32) -> Result<Coverage> {
    let area_factor = area / (cell * cell);
    ensure!(area_factor.is_finite(), "网格采样面积超出体素范围");
    let mut coverage = Coverage::new();
    for sample in samples {
        ensure!(
            sample.weight.is_finite() && sample.weight >= 0.0,
            "网格样本权重无效"
        );
        let grid = sample.position.map(|axis| axis / cell - 0.5);
        ensure!(
            grid.iter()
                .all(|axis| axis.is_finite() && axis.abs() < 33_554_432.0),
            "网格发射超出格点坐标范围"
        );
        let base = grid.map(f32::floor);
        let fraction: [f32; 3] = std::array::from_fn(|axis| grid[axis] - base[axis]);
        for corner in 0..8 {
            let offset = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
            let weight = sample.weight
                * area_factor
                * (0..3)
                    .map(|axis| {
                        if offset[axis] == 0 {
                            1.0 - fraction[axis]
                        } else {
                            fraction[axis]
                        }
                    })
                    .product::<f32>();
            if weight > 0.0 {
                let target = std::array::from_fn(|axis| base[axis] as i32 + offset[axis]);
                let total = coverage.entry(target).or_default();
                *total = (*total + weight).min(1.0);
            }
        }
    }
    Ok(coverage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotated_ellipsoid_uses_projected_radii_for_tile_bounds() {
        use crate::library::handles::{AnalyticCollider, Collider, RigidTransform};
        let pose = RigidTransform::euler_xyz([1., 2., 3.], [0., 0., 45.]).unwrap();
        let mut collider = Collider::analytic(
            AnalyticCollider::Ellipsoid {
                radii: [3., 1., 0.5],
            },
            pose,
        )
        .unwrap();
        let bounds = Bounds::collider(&collider.frame(0.1).unwrap(), 0.1);
        for (axis, extent) in [5_f32.sqrt(), 5_f32.sqrt(), 0.5].into_iter().enumerate() {
            let origin = pose.position()[axis];
            assert!((bounds.min[axis] - (origin - extent)).abs() < 1e-5);
            assert!((bounds.max[axis] - (origin + extent)).abs() < 1e-5);
        }
        for invalid in [0., -1., 32.1, f32::NAN] {
            assert!(
                Collider::analytic(
                    AnalyticCollider::Ellipsoid {
                        radii: [1., invalid, 1.]
                    },
                    pose,
                )
                .is_err()
            );
        }
    }

    #[test]
    fn tile_lists_enforce_budget_before_extending_the_table() {
        let bounds = BrickBox {
            min: [0; 3],
            max: [0; 3],
        };
        let groups: [&[(u32, Option<BrickBox>)]; 3] =
            [&[(0, Some(bounds))], &[(1, None), (2, None)], &[]];
        let pack = |limit| tile_lists_with_limit([Some([0; 3])].into_iter(), 1, groups, limit);
        assert_eq!(pack(11).unwrap().len(), 11);
        assert!(pack(7).unwrap_err().to_string().contains("表头"));
        assert!(pack(9).is_err());
        assert!(pack(10).is_err());
        assert!(tile_lists_with_limit([None, Some([0; 3])].into_iter(), 1, groups, 11).is_err());
    }

    #[test]
    fn tile_lists_limit_local_sources_and_share_global_forces() {
        let left = BrickBox {
            min: [-1, 0, 0],
            max: [-1, 0, 0],
        };
        let data = tile_lists(
            [Some([-1, 0, 0]), Some([0, 0, 0]), None].into_iter(),
            3,
            [
                &[(0, Some(left))],
                &[(5, None), (6, Some(left))],
                &[(2, None)],
            ],
        )
        .unwrap();
        let indices = |slot: usize, kind: usize| {
            let header = slot * 8 + kind * 2;
            let start = data[header] as usize;
            &data[start..start + data[header + 1] as usize]
        };
        assert_eq!(indices(0, 0), [0]);
        assert!(indices(1, 0).is_empty());
        assert_eq!(indices(0, 1), [5, 6]);
        assert_eq!(indices(1, 1), [5]);
        assert_eq!(indices(0, 2), [2]);
        assert_eq!(data[4], data[12]);
        assert!(indices(2, 2).is_empty());
    }

    #[test]
    fn mesh_coverage_respects_centers_and_both_lattices() {
        let samples = [SurfaceSample {
            position: [-0.5, 0.5, 0.5],
            weight: 1.0,
        }];
        let fine = rasterize(&samples, 1.0, 1.0).unwrap();
        assert_eq!(fine, [([-1, 0, 0], 1.0)].into());
        let coarse = rasterize(&samples, 1.0, 2.0).unwrap();
        assert_eq!(coarse.len(), 8);
        assert!((coarse.values().sum::<f32>() - 0.25).abs() < 1.0e-6);
    }
}
