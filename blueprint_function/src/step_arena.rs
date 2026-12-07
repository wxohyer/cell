//! Shared bounded 32-bit guest step arena helper for `cell_blueprint_function`.
//! Deduplicates linear-memory allocation and 8-byte response descriptor writing
//! across cooperative step-based WASM guests.

#![cfg(target_arch = "wasm32")]

pub(crate) struct StepAllocation {
    pub(crate) ptr: u32,
    pub(crate) bytes: Box<[u8]>,
}

pub(crate) fn alloc_in_step_arena(
    allocations: &mut Vec<StepAllocation>,
    started: bool,
    length: u32,
) -> u32 {
    let n = length as usize;
    if started
        || n == 0
        || n > 65536
        || allocations.len() >= 3
        || allocations.iter().map(|x| x.bytes.len()).sum::<usize>() + n > 65536 + 24
    {
        return 0;
    }
    let bytes = vec![0; n].into_boxed_slice();
    let Some(ptr) = crate::guest_ptr_u32(bytes.as_ptr()) else {
        return 0;
    };
    allocations.push(StepAllocation { ptr, bytes });
    ptr
}

pub(crate) fn write_step_response(
    allocations: &mut Vec<StepAllocation>,
    descriptor_ptr: u32,
    response_bytes: Vec<u8>,
) -> Option<()> {
    if allocations.len() > 3 {
        allocations.truncate(3);
    }
    let bytes = response_bytes.into_boxed_slice();
    let ptr = crate::guest_ptr_u32(bytes.as_ptr())?;
    let len = u32::try_from(bytes.len()).ok()?;
    let desc = allocations.iter_mut().find(|x| x.ptr == descriptor_ptr)?;
    desc.bytes[..4].copy_from_slice(&ptr.to_le_bytes());
    desc.bytes[4..].copy_from_slice(&len.to_le_bytes());
    allocations.push(StepAllocation { ptr, bytes });
    Some(())
}
