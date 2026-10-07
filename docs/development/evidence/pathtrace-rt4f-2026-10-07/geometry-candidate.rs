//! One canonical geometry allocation: header, hot positions, then cold attributes.
//! Header words are [triangle count, hot base=1, cold base=1+3*T, ABI tag].
//! CPU get/iter reconstruct a Copy value on the stack; no legacy triangle Vec
//! remains resident alongside the stream. Floats are copied as raw u32 bits.
use super::{GpuTriangle, MAX_STORAGE_BYTES, TraceResult, memory};
use std::mem::size_of;

pub(super) const ABI_TAG: u32 = u32::from_le_bytes(*b"HC01");
const HEADER_RECORDS: usize = 1;
const HOT_RECORDS: usize = 3;
const COLD_RECORDS: usize = 15;
const TRIANGLE_RECORDS: usize = HOT_RECORDS + COLD_RECORDS;
const ZERO_CHUNK_RECORDS: usize = 1024;

#[derive(Clone, Debug)]
pub(super) struct GeometryStream {
    records: Vec<[u32; 4]>,
}

struct Layout {
    records: usize,
    bytes: usize,
    header: [u32; 4],
}

fn layout(count: usize) -> TraceResult<Layout> {
    let count_word = u32::try_from(count).map_err(|_| "geometry triangle count overflow")?;
    let cold = count
        .checked_mul(HOT_RECORDS)
        .and_then(|n| n.checked_add(HEADER_RECORDS))
        .ok_or("geometry hot offset overflow")?;
    let cold_word = u32::try_from(cold).map_err(|_| "geometry hot offset overflow")?;
    let records = count
        .checked_mul(TRIANGLE_RECORDS)
        .and_then(|n| n.checked_add(HEADER_RECORDS))
        .ok_or("geometry record count overflow")?;
    let bytes = records
        .checked_mul(size_of::<[u32; 4]>())
        .ok_or("geometry byte count overflow")?;
    // Caller still owns scene/CPU/device admission. This private constructor
    // cannot allocate beyond the unchanged single-storage-binding ceiling.
    if bytes > MAX_STORAGE_BYTES {
        return Err("geometry stream exceeds 128 MiB storage binding budget".into());
    }
    Ok(Layout {
        records,
        bytes,
        header: [count_word, HEADER_RECORDS as u32, cold_word, ABI_TAG],
    })
}

impl GeometryStream {
    pub(super) fn planned_bytes(count: usize) -> TraceResult<usize> {
        layout(count).map(|layout| layout.bytes)
    }

    /// Allocate exactly once using the filtered count forecast. Zeroing is
    /// chunked and cancellable; no partially initialized stream is published.
    pub(super) fn new(count: usize, check: &dyn Fn() -> TraceResult<()>) -> TraceResult<Self> {
        let layout = layout(count)?;
        check()?;
        let mut records = memory::reserved(layout.records)?;
        while records.len() < layout.records {
            check()?;
            let end = records
                .len()
                .saturating_add(ZERO_CHUNK_RECORDS)
                .min(layout.records);
            records.resize(end, [0; 4]);
        }
        check()?;
        records[0] = layout.header;
        Ok(Self { records })
    }

    pub(super) fn count(&self) -> usize {
        self.records[0][0] as usize
    }

    #[cfg(test)]
    pub(super) fn records(&self) -> &[[u32; 4]] {
        &self.records
    }

    pub(super) fn as_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.records)
    }

    pub(super) fn byte_len(&self) -> usize {
        self.records.len() * size_of::<[u32; 4]>()
    }

    pub(super) fn capacity_bytes(&self) -> usize {
        self.records.capacity() * size_of::<[u32; 4]>()
    }

    fn ranges(&self, index: usize) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        if index >= self.count() {
            return None;
        }
        // Constructor validates the complete layout before allocation. Records
        // are private and set never touches the header, so these offsets cannot
        // overflow or cross the admitted canonical allocation.
        let hot = self.records[0][1] as usize + index * HOT_RECORDS;
        let cold = self.records[0][2] as usize + index * COLD_RECORDS;
        Some((hot..hot + HOT_RECORDS, cold..cold + COLD_RECORDS))
    }

    /// Preserve the supplied triangle's vertex order and every float bit. The
    /// caller supplies the final SAH index; source ordinal remains in cold data.
    pub(super) fn set(&mut self, index: usize, triangle: &GpuTriangle) -> TraceResult<()> {
        let (hot, cold) = self
            .ranges(index)
            .ok_or("geometry triangle index outside stream")?;
        let words: &[[u32; 4]; TRIANGLE_RECORDS] = bytemuck::cast_ref(triangle);
        self.records[hot].copy_from_slice(&words[..HOT_RECORDS]);
        self.records[cold].copy_from_slice(&words[HOT_RECORDS..]);
        Ok(())
    }

    pub(super) fn get(&self, index: usize) -> Option<GpuTriangle> {
        let (hot, cold) = self.ranges(index)?;
        let mut words = [[0u32; 4]; TRIANGLE_RECORDS];
        words[..HOT_RECORDS].copy_from_slice(&self.records[hot]);
        words[HOT_RECORDS..].copy_from_slice(&self.records[cold]);
        Some(bytemuck::cast(words))
    }

    #[cfg(test)]
    pub(super) fn iter(
        &self,
    ) -> impl ExactSizeIterator<Item = GpuTriangle> + DoubleEndedIterator + '_ {
        (0..self.count()).map(|index| self.get(index).expect("private canonical geometry layout"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn triangle(seed: u32, source: u32) -> GpuTriangle {
        let words: [[u32; 4]; TRIANGLE_RECORDS] = std::array::from_fn(|record| {
            std::array::from_fn(|lane| {
                seed.rotate_left((record + lane) as u32)
                    ^ (record as u32 * 0x0101_0101)
                    ^ lane as u32
            })
        });
        let mut triangle: GpuTriangle = bytemuck::cast(words);
        // Include NaN payloads, negative zero and an exact source ordinal. No
        // float conversion/normalization is permitted inside this container.
        triangle.positions[0][0] = f32::from_bits(0x7fc0_0123);
        triangle.normals[0][3] = source as f32;
        triangle.colors[2][3] = f32::from_bits(0x8000_0000);
        triangle
    }

    #[test]
    fn full_payload_roundtrips_in_hot_cold_order_with_one_owner() {
        let expected = [
            triangle(0x1234_5678, 7),
            triangle(0xdead_beef, 1031),
            triangle(0xa5a5_a5a5, 199999),
        ];
        let mut geometry = GeometryStream::new(expected.len(), &|| Ok(())).unwrap();
        for index in [2, 0, 1] {
            geometry.set(index, &expected[index]).unwrap();
        }
        assert_eq!(geometry.records()[0], [3, 1, 10, ABI_TAG]);
        assert_eq!(geometry.count(), expected.len());
        assert_eq!(geometry.byte_len(), 3 * 288 + 16);
        assert_eq!(geometry.capacity_bytes(), geometry.byte_len());
        assert_eq!(geometry.as_bytes().len(), geometry.byte_len());
        assert_eq!(size_of::<GeometryStream>(), size_of::<Vec<[u32; 4]>>());
        for (index, expected) in expected.iter().enumerate() {
            let recovered = geometry.get(index).unwrap();
            assert_eq!(bytemuck::bytes_of(&recovered), bytemuck::bytes_of(expected));
            let words: &[[u32; 4]; TRIANGLE_RECORDS] = bytemuck::cast_ref(expected);
            assert_eq!(
                &geometry.records()[1 + index * 3..1 + (index + 1) * 3],
                &words[..3]
            );
            assert_eq!(
                &geometry.records()[10 + index * 15..10 + (index + 1) * 15],
                &words[3..]
            );
            assert_eq!(
                recovered.normals[0][3].to_bits(),
                expected.normals[0][3].to_bits()
            );
        }
        let mut iter = geometry.iter();
        assert_eq!(iter.len(), 3);
        assert_eq!(
            bytemuck::bytes_of(&iter.next_back().unwrap()),
            bytemuck::bytes_of(&expected[2])
        );
        assert_eq!(iter.len(), 2);
        assert_eq!(
            bytemuck::bytes_of(&iter.next().unwrap()),
            bytemuck::bytes_of(&expected[0])
        );
        assert_eq!(
            bytemuck::bytes_of(&iter.next().unwrap()),
            bytemuck::bytes_of(&expected[1])
        );
        assert_eq!(iter.len(), 0);
        assert!(iter.next().is_none());
        let cloned = geometry.clone();
        assert_eq!(cloned.records(), geometry.records());
        assert_eq!(cloned.capacity_bytes(), cloned.byte_len());
    }

    #[test]
    fn header_empty_and_zero_initialized_facades_are_well_formed() {
        let empty = GeometryStream::new(0, &|| Ok(())).unwrap();
        assert_eq!(empty.records(), &[[0, 1, 1, ABI_TAG]]);
        assert_eq!(empty.byte_len(), 16);
        assert_eq!(empty.capacity_bytes(), 16);
        assert_eq!(empty.iter().len(), 0);
        assert!(empty.get(0).is_none());
        let geometry = GeometryStream::new(2, &|| Ok(())).unwrap();
        assert_eq!(geometry.records()[0], [2, 1, 7, ABI_TAG]);
        assert!(geometry.records()[1..].iter().all(|word| *word == [0; 4]));
        for triangle in geometry.iter() {
            assert!(bytemuck::bytes_of(&triangle).iter().all(|word| *word == 0));
        }
    }

    #[test]
    fn checked_layout_rejects_overflow_and_unbounded_storage_without_allocation() {
        let maximum = (MAX_STORAGE_BYTES - 16) / 288;
        assert!(GeometryStream::planned_bytes(maximum).unwrap() <= MAX_STORAGE_BYTES);
        assert!(
            GeometryStream::planned_bytes(maximum + 1)
                .unwrap_err()
                .contains("storage")
        );
        for count in [usize::MAX, u32::MAX as usize] {
            assert!(GeometryStream::planned_bytes(count).is_err());
            assert!(
                GeometryStream::new(count, &|| panic!(
                    "overflow must reject before allocation/check"
                ))
                .is_err()
            );
        }
        assert_eq!(GeometryStream::planned_bytes(0).unwrap(), 16);
        assert_eq!(GeometryStream::planned_bytes(1).unwrap(), 304);
    }

    #[test]
    fn out_of_range_set_is_atomic_and_get_never_panics() {
        let mut geometry = GeometryStream::new(1, &|| Ok(())).unwrap();
        let payload = triangle(7, 29);
        geometry.set(0, &payload).unwrap();
        let before = geometry.records().to_vec();
        for index in [1, usize::MAX] {
            assert!(geometry.set(index, &payload).is_err());
            assert!(geometry.get(index).is_none());
            assert_eq!(geometry.records(), before);
        }
        let mut empty = GeometryStream::new(0, &|| Ok(())).unwrap();
        assert!(empty.set(0, &payload).is_err());
        assert_eq!(empty.records(), &[[0, 1, 1, ABI_TAG]]);
    }

    #[test]
    fn initialization_cancels_before_allocation_mid_chunk_and_before_publication() {
        assert_eq!(
            GeometryStream::new(4, &|| Err("cancel before allocation".into())).unwrap_err(),
            "cancel before allocation"
        );
        let calls = Cell::new(0);
        let complete = GeometryStream::new(256, &|| {
            calls.set(calls.get() + 1);
            Ok(())
        })
        .unwrap();
        let checkpoints = calls.get();
        assert!(
            checkpoints >= 6,
            "4609 records require multiple bounded zero chunks"
        );
        assert_eq!(
            complete.capacity_bytes(),
            GeometryStream::planned_bytes(256).unwrap()
        );
        for stop in [3, 4, checkpoints] {
            calls.set(0);
            let result = GeometryStream::new(256, &|| {
                calls.set(calls.get() + 1);
                if calls.get() == stop {
                    Err("cancelled initialization".into())
                } else {
                    Ok(())
                }
            });
            assert_eq!(result.unwrap_err(), "cancelled initialization");
            assert_eq!(calls.get(), stop);
        }
    }
}
