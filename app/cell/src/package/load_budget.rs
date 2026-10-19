//! Conservative admission credits, reserved for the entire candidate before
//! reading domain chunks. These credits are deliberately stricter than source
//! bytes and are not an assertion about exact process RSS.
use super::*;

pub const MAX_LOAD_CREDITS: u64 = 512 * 1024 * 1024;
#[derive(Clone, Copy)]
pub struct LoadLimits {
    pub max_resident_credits: u64,
}
impl Default for LoadLimits {
    fn default() -> Self {
        Self {
            max_resident_credits: MAX_LOAD_CREDITS,
        }
    }
}

/// Retained with the decoded package and its prepared input. Cancellation only
/// drops this reservation when all actual owners of the candidate have dropped.
pub struct LoadAdmission {
    credits: Mutex<u64>,
    limit: u64,
}
impl LoadAdmission {
    pub fn credits(&self) -> u64 {
        *self.credits.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn add_program(&self, credits: u64) -> Result<(), String> {
        let mut total = self.credits.lock().map_err(|_| "加载预算锁损坏")?;
        let next = total.checked_add(credits).ok_or("程序派生预算算术溢出")?;
        if next > self.limit {
            return Err("程序派生驻留预算不足，尚未物化".into());
        }
        *total = next;
        Ok(())
    }
}
impl LoadAdmission {
    pub fn reserve(
        manifest: &Manifest,
        manifest_length: u64,
        profile: &str,
        capabilities: &BTreeSet<String>,
        limits: LoadLimits,
    ) -> Result<Arc<Self>, String> {
        if limits.max_resident_credits > MAX_LOAD_CREDITS {
            return Err("加载预算只能收紧".into());
        }
        let mut credits = 0u64;
        let mut add = |length: u64, multiplier: u64, fixed: u64| -> Result<(), String> {
            credits = credits
                .checked_add(
                    length
                        .checked_mul(multiplier)
                        .and_then(|v| v.checked_add(fixed))
                        .ok_or("加载预算算术溢出")?,
                )
                .ok_or("加载预算算术溢出")?;
            if credits > limits.max_resident_credits {
                return Err("项目加载驻留预算不足（包含程序、绑定计划及解码目录）".into());
            }
            Ok(())
        };
        // The reader owns an index, this loader owns a second manifest and
        // per-resource metadata. Leave room for bounded transient reader data.
        add(
            manifest_length,
            16,
            ReaderLimits::default().max_payload_bytes_in_flight,
        )?;
        let chunks = manifest
            .chunks
            .iter()
            .map(|c| (c.id.as_str(), c.decoded_length))
            .collect::<BTreeMap<_, _>>();
        let length = |id: &str| {
            chunks
                .get(id)
                .copied()
                .ok_or_else(|| format!("加载预算引用不存在的块：{id}"))
        };
        let mut programs = BTreeSet::new();
        for record in &manifest.resources {
            let descriptor = length(&record.runtime_descriptor_chunk)?;
            // Descriptor bytes are actually retained per resource. Other DTOs
            // and later prepared clones receive conservative expansion credits.
            add(
                descriptor,
                if record.domain_codec.id == program_codec::PROGRAM_SCHEMA_ID {
                    2
                } else {
                    32
                },
                64 * 1024,
            )?;
            if record.domain_codec.id == program_codec::PROGRAM_SCHEMA_ID {
                programs.insert(record.runtime_descriptor_chunk.as_str());
            }
            if let Some(behavior) = &record.behavior {
                programs.insert(behavior.program_chunk.as_str());
                add(length(&behavior.binding_plan_chunk)?, 32, 64 * 1024)?;
            }
            for plan in &record.constructor_bindings {
                add(length(&plan.binding_plan_chunk)?, 32, 64 * 1024)?;
            }
            if let Some(variant) = record
                .variants
                .iter()
                .filter(|v| {
                    v.target_profile == profile
                        && v.requires.iter().all(|r| capabilities.contains(r))
                })
                .min_by_key(|v| v.fallback_order)
            {
                // Parts remain live while the assembled raw source and decoder
                // results are prepared. Repeated references are charged again
                // unless the actual loader shares that allocation.
                for id in &variant.payload_chunks {
                    add(
                        length(id)?,
                        if record.domain_codec.id
                            == cell_resources::runtime_source::RAW_RUNTIME_SOURCE_SCHEMA_ID
                        {
                            3
                        } else {
                            2
                        },
                        0,
                    )?;
                }
            }
        }
        if !programs.is_empty() {
            // One sequential conversion workspace, never one worst-case charge
            // per tiny program. Index/scratch maxima come from the runtime.
            add(
                (blueprint::MAX_PREPARED_INDEX_BYTES + blueprint::MAX_PREPARED_SCRATCH_BYTES)
                    as u64,
                1,
                16 * 1024 * 1024,
            )?;
        }
        for id in programs {
            // Encoded/typed DTO backing is reserved before parsing. An opaque
            // codec candidate reports hidden node expansion before Node::new;
            // add_program commits that cost once for this actual cached Arc.
            add(length(id)?, 32, 0)?;
        }
        Ok(Arc::new(Self {
            credits: Mutex::new(credits),
            limit: limits.max_resident_credits,
        }))
    }
}
