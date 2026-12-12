//! 稀疏求解器和渲染器共享的世界瓦片目录。

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, ensure};

use super::volume_lighting::BrickBox;

pub const BRICKS_PER_TILE: i32 = 4;
pub const TILE_BRICK_COUNT: u32 = 64;
pub const RECORD_WORDS: usize = 32;
pub const HASH_ROW: usize = 256;
pub(super) fn hash_capacity(tile_capacity: usize) -> usize {
    (tile_capacity * 2).max(HASH_ROW).next_power_of_two()
}

const LINGER_STEPS: u64 = 60;
type Coord = [i32; 3];

#[derive(Clone, Copy)]
struct Tile {
    coord: Coord,
    needed: u64,
    closing_at: Option<u64>,
}

pub struct TileTables {
    pub records: Vec<i32>,
    pub hash: Vec<[i32; 4]>,
    pub tiles: Vec<[i32; 4]>,
    pub boxes: Vec<BrickBox>,
}

#[derive(Default)]
pub struct TileDirectory {
    entries: BTreeMap<Coord, usize>,
    slots: Vec<Option<Tile>>,
    free: BTreeSet<usize>,
    created: BTreeSet<usize>,
    ground: bool,
    changed: bool,
    version: u64,
    step: u64,
}

impl TileDirectory {
    pub fn new(ground: bool) -> Self {
        Self {
            ground,
            changed: true,
            ..Default::default()
        }
    }

    pub fn slots_used(&self) -> usize {
        self.slots.len()
    }
    pub fn changed(&self) -> bool {
        self.changed
    }
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn coordinates(&self) -> impl Iterator<Item = Option<Coord>> + '_ {
        self.slots.iter().map(|tile| tile.map(|tile| tile.coord))
    }

    pub fn set_ground(&mut self, ground: bool) {
        if self.ground == ground {
            return;
        }
        self.ground = ground;
        if ground {
            for tile in self.slots.iter_mut().flatten() {
                if tile.coord[1] < 0 {
                    tile.closing_at.get_or_insert(self.step);
                }
            }
        }
        self.changed = true;
    }

    pub fn slot(&self, tile: Coord) -> Option<usize> {
        self.entries.get(&tile).copied()
    }

    pub fn brick_id(&self, brick: Coord) -> Option<usize> {
        let tile = brick.map(|axis| axis.div_euclid(BRICKS_PER_TILE));
        let [x, y, z] = brick.map(|axis| axis.rem_euclid(BRICKS_PER_TILE) as usize);
        Some(self.slot(tile)? * TILE_BRICK_COUNT as usize + x + y * 4 + z * 16)
    }

    /// 超出预算时不改变已有目录，也不分配部分包围盒。
    pub fn need(&mut self, min: Coord, max: Coord, step: u64, capacity: usize) -> Result<()> {
        ensure!(self.try_need(min, max, step, capacity)?, "瓦片目录已满");
        Ok(())
    }

    /// 返回是否容纳了完整范围。预算不足时保留已有目录。
    pub(super) fn try_need(
        &mut self,
        min: Coord,
        max: Coord,
        step: u64,
        capacity: usize,
    ) -> Result<bool> {
        let mut min = min;
        if self.ground {
            min[1] = min[1].max(0);
        }
        if (0..3).any(|i| min[i] > max[i]) {
            return Ok(true);
        }
        ensure!(
            min.iter()
                .chain(&max)
                .all(|n| (-536_870_911..=536_870_910).contains(n)),
            "瓦片坐标超出砖块地址范围"
        );
        let count = (0..3).try_fold(1_u64, |total, i| {
            total.checked_mul((i64::from(max[i]) - i64::from(min[i]) + 1) as u64)
        });
        let Some(count) = count.filter(|&count| count <= capacity as u64) else {
            return Ok(false);
        };
        let coordinates = (min[2]..=max[2]).flat_map(|z| {
            (min[1]..=max[1]).flat_map(move |y| (min[0]..=max[0]).map(move |x| [x, y, z]))
        });
        let remaining = capacity.saturating_sub(self.entries.len());
        // 空槽足够放下整盒时，跳过用于保证原子性的预扫描。
        if count > remaining as u64
            && coordinates
                .clone()
                .filter(|coord| !self.entries.contains_key(coord))
                .nth(remaining)
                .is_some()
        {
            return Ok(false);
        }
        for coord in coordinates {
            if let Some(&slot) = self.entries.get(&coord) {
                let tile = self.slots[slot].as_mut().expect("目录中的瓦片必须有槽位");
                tile.needed = step;
                if tile.closing_at.take().is_some() {
                    self.changed = true;
                }
                continue;
            }
            let tile = Tile {
                coord,
                needed: step,
                closing_at: None,
            };
            let slot = if let Some(slot) = self.free.pop_first() {
                self.slots[slot] = Some(tile);
                slot
            } else {
                self.slots.push(Some(tile));
                self.slots.len() - 1
            };
            self.entries.insert(coord, slot);
            self.created.insert(slot);
            self.changed = true;
        }
        Ok(true)
    }

    /// GPU 已处理上一轮关闭标记后，回收对应的瓦片槽位。
    pub fn retire(&mut self, step: u64) {
        self.step = step;
        for (slot, entry) in self.slots.iter_mut().enumerate() {
            let Some(tile) = entry.as_mut() else {
                continue;
            };
            // 调用方提交成功后才推进步号，失败重试时保留尚未提交的关闭标记。
            if tile.closing_at.is_some_and(|closing_at| closing_at < step) {
                self.entries.remove(&tile.coord);
                self.free.insert(slot);
                self.created.remove(&slot);
                *entry = None;
                self.changed = true;
            } else if tile.closing_at.is_none() && step.saturating_sub(tile.needed) > LINGER_STEPS {
                tile.closing_at = Some(step);
                self.changed = true;
            }
        }
        while self.slots.last().is_some_and(Option::is_none) {
            self.slots.pop();
            self.free.remove(&self.slots.len());
        }
    }

    pub fn take_created(&mut self) -> impl Iterator<Item = usize> + use<> {
        std::mem::take(&mut self.created).into_iter()
    }

    /// 合并本次新建的相邻槽位，跳过仍持有烟火数据的槽位。
    pub(super) fn take_created_ranges(&mut self) -> impl Iterator<Item = (usize, usize)> + use<> {
        let mut slots = self.take_created().peekable();
        std::iter::from_fn(move || {
            let first = slots.next()?;
            let mut end = first + 1;
            while slots.next_if_eq(&end).is_some() {
                end += 1;
            }
            Some((first, end - first))
        })
    }

    pub fn tables(&mut self, capacity: usize) -> Result<TileTables> {
        ensure!(
            capacity >= self.slots.len() && capacity <= u16::MAX as usize,
            "瓦片表容量无效"
        );
        let (clusters, cluster_of) = self.clusters();
        let mut records = vec![-1; capacity * RECORD_WORDS];
        // GPU 用整张哈希纹理的容量作为掩码，直接生成对应的哈希表。
        let hash_len = hash_capacity(capacity);
        let mut hash = vec![[-1; 4]; hash_len];
        let mut tiles = vec![[0, 0, 0, -1]; capacity];
        for (slot, record) in records.chunks_exact_mut(RECORD_WORDS).enumerate() {
            let Some(tile) = self.slots.get(slot).copied().flatten() else {
                record[..4].fill(0);
                continue;
            };
            let [x, y, z] = tile.coord;
            record[..4].copy_from_slice(&[x, y, z, if tile.closing_at.is_some() { 2 } else { 1 }]);
            let mut entry = tile_hash(tile.coord) as usize & (hash_len - 1);
            while hash[entry][3] >= 0 {
                entry = (entry + 1) & (hash_len - 1);
            }
            hash[entry] = [x, y, z, slot as i32];
            for (offset, neighbor) in neighbors(tile.coord).enumerate() {
                if let Some(slot) = self.slot(neighbor) {
                    record[4 + offset] = slot as i32;
                }
            }
            tiles[slot] = [x, y, z, cluster_of[slot] as i32];
        }
        self.changed = false;
        self.version = self.version.wrapping_add(1);
        let boxes = clusters
            .into_iter()
            .map(|(min, max)| BrickBox {
                min: min.map(|axis| axis * BRICKS_PER_TILE),
                max: max.map(|axis| axis * BRICKS_PER_TILE + BRICKS_PER_TILE - 1),
            })
            .collect();
        Ok(TileTables {
            records,
            hash,
            tiles,
            boxes,
        })
    }

    fn clusters(&self) -> (Vec<(Coord, Coord)>, Vec<usize>) {
        let mut groups = vec![usize::MAX; self.slots.len()];
        let mut boxes = Vec::new();
        for (slot, tile) in self.slots.iter().enumerate() {
            let Some(tile) = tile else {
                continue;
            };
            if groups[slot] != usize::MAX {
                continue;
            }
            let index = boxes.len();
            let mut bounds = (tile.coord, tile.coord);
            let mut stack = vec![tile.coord];
            groups[slot] = index;
            while let Some(coord) = stack.pop() {
                bounds = union(bounds, (coord, coord));
                for neighbor in neighbors(coord) {
                    if let Some(slot) = self.slot(neighbor)
                        && groups[slot] == usize::MAX
                    {
                        groups[slot] = index;
                        stack.push(neighbor);
                    }
                }
            }
            boxes.push(bounds);
        }
        // 分离的连通分量也可能拥有相交的包围盒，合并后重新扫描。
        let mut parent: Vec<_> = (0..boxes.len()).collect();
        loop {
            let mut changed = false;
            for a in 0..boxes.len() {
                if parent[a] != a {
                    continue;
                }
                for b in a + 1..boxes.len() {
                    if parent[b] != b {
                        continue;
                    }
                    if (0..3)
                        .all(|i| boxes[a].0[i] <= boxes[b].1[i] && boxes[b].0[i] <= boxes[a].1[i])
                    {
                        boxes[a] = union(boxes[a], boxes[b]);
                        parent[b] = a;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut output = Vec::new();
        let mut indices = vec![0; boxes.len()];
        for (index, bounds) in boxes.into_iter().enumerate() {
            if parent[index] == index {
                indices[index] = output.len();
                output.push(bounds);
            }
        }
        for index in groups.iter_mut().filter(|i| **i != usize::MAX) {
            while *index != parent[*index] {
                *index = parent[*index];
            }
            *index = indices[*index];
        }
        (output, groups)
    }
}

fn tile_hash([x, y, z]: Coord) -> u32 {
    x.wrapping_mul(73_856_093) as u32
        ^ y.wrapping_mul(19_349_663) as u32
        ^ z.wrapping_mul(83_492_791) as u32
}

fn neighbors([x, y, z]: Coord) -> impl Iterator<Item = Coord> {
    (-1..=1).flat_map(move |dz| {
        (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| [x + dx, y + dy, z + dz]))
    })
}

fn union((a, b): (Coord, Coord), (c, d): (Coord, Coord)) -> (Coord, Coord) {
    (
        std::array::from_fn(|i| a[i].min(c[i])),
        std::array::from_fn(|i| b[i].max(d[i])),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_hash_against_texture_capacity() {
        let mut directory = TileDirectory::new(false);
        directory.need([1, 0, 0], [1, 0, 0], 0, 512).unwrap();
        let tables = directory.tables(512).unwrap();
        assert_eq!(tables.hash.len(), 1024);
        assert_eq!(
            tables.hash[tile_hash([1, 0, 0]) as usize & 1023],
            [1, 0, 0, 0]
        );
    }

    #[test]
    fn new_slot_ranges_do_not_clear_resident_tiles() {
        let mut directory = TileDirectory::new(false);
        for tile in [[0, -1, 0], [1, 0, 0], [2, -1, 0], [3, 0, 0]] {
            directory.need(tile, tile, 0, 4).unwrap();
        }
        assert_eq!(
            directory.take_created_ranges().collect::<Vec<_>>(),
            [(0, 4)]
        );
        directory.set_ground(true);
        directory.retire(1);
        directory.need([4, 0, 0], [5, 0, 0], 1, 4).unwrap();
        assert_eq!(
            directory.take_created_ranges().collect::<Vec<_>>(),
            [(0, 1), (2, 1)]
        );
        assert_eq!(directory.slot([1, 0, 0]), Some(1));
        assert_eq!(directory.slot([3, 0, 0]), Some(3));
        assert!(directory.take_created_ranges().next().is_none());
    }

    #[test]
    fn capacity_rejection_keeps_tile_slots_and_allows_smaller_retries() {
        let mut directory = TileDirectory::new(false);
        let origin = [0, 0, 0];
        let resident = [0, 1, 0];
        assert!(directory.try_need(resident, resident, 0, 2).unwrap());
        let resident_slot = directory.slot(resident);
        directory.tables(2).unwrap();

        // 包围盒本身过大与剩余容量不足都可恢复，目录不应留下部分槽位。
        assert!(directory.need(origin, [2, 0, 0], 1, 2).is_err());
        assert!(!directory.try_need(origin, [1, 0, 0], 1, 2).unwrap());
        assert_eq!(directory.slot(resident), resident_slot);
        assert_eq!(directory.slot(origin), None);
        assert!(!directory.changed());

        assert!(directory.try_need(origin, origin, 1, 2).unwrap());
        // 目录已满时，完全命中的范围仍能成功续期。
        assert!(directory.try_need(origin, resident, 2, 2).unwrap());
        directory.tables(2).unwrap();
        directory.retire(LINGER_STEPS + 2);
        assert_eq!(directory.slot(resident), resident_slot);
        assert!(!directory.changed());
    }

    #[test]
    fn failed_step_cannot_recycle_a_tile_before_gpu_closes_it() {
        let mut directory = TileDirectory::new(false);
        let tile = [0, 0, 0];
        let next = [1, 0, 0];
        assert!(directory.try_need(tile, tile, 0, 1).unwrap());
        let closing_step = LINGER_STEPS + 1;
        directory.retire(closing_step);
        assert_eq!(directory.tables(1).unwrap().records[3], 2);

        // 失败后重试仍使用原来的步号，不能将关闭中的槽位交给其他坐标。
        directory.retire(closing_step);
        assert_eq!(directory.slot(tile), Some(0));
        assert!(!directory.try_need(next, next, closing_step, 1).unwrap());

        directory.retire(closing_step + 1);
        assert_eq!(directory.slot(tile), None);
        assert!(directory.try_need(next, next, closing_step + 1, 1).unwrap());
        assert_eq!(directory.slot(next), Some(0));
    }
}
