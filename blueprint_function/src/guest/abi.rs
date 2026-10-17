//! A fresh guest instance owns one bounded arena and accepts one invocation.
//! Host addresses must refer to exact buffers returned by cell_alloc; no raw
//! slice is reconstructed from an arbitrary numeric pointer.

use super::GuestLibrary;
use crate::{
    NodeResult,
    wire::{self, WireLimits},
};
use std::cell::RefCell;

struct Allocation {
    pointer: u32,
    bytes: Box<[u8]>,
}
struct Arena {
    allocations: Vec<Allocation>,
    input_bytes: usize,
    invoked: bool,
}

thread_local! {
    static ARENA: RefCell<Arena> = const { RefCell::new(Arena { allocations: Vec::new(), input_bytes: 0, invoked: false }) };
}

/// Requests and the eight-byte descriptor are the only host allocations.
/// Returning zero reports failure without changing existing valid buffers.
pub fn allocate(length: u32) -> u32 {
    allocate_limited(length, WireLimits::default().request_bytes)
}
pub fn allocate_typed(length: u32) -> u32 {
    allocate_limited(
        length,
        crate::typed::wire::WireLimits::default().request_bytes,
    )
}
fn allocate_limited(length: u32, limit: usize) -> u32 {
    let length = length as usize;
    if length == 0 || length > limit {
        return 0;
    }
    ARENA.with(|arena| {
        let Ok(mut arena) = arena.try_borrow_mut() else {
            return 0;
        };
        if arena.invoked
            || arena.allocations.len() >= 2
            || arena
                .input_bytes
                .checked_add(length)
                .is_none_or(|bytes| bytes > limit + 8)
        {
            return 0;
        }
        let bytes = vec![0; length].into_boxed_slice();
        let pointer = bytes.as_ptr() as usize as u32;
        if pointer == 0 {
            return 0;
        }
        arena.input_bytes += length;
        arena.allocations.push(Allocation { pointer, bytes });
        pointer
    })
}

pub fn invoke(
    make_library: fn() -> NodeResult<GuestLibrary>,
    entry_key: u32,
    request_ptr: u32,
    request_len: u32,
    response_meta_ptr: u32,
) -> i32 {
    let limits = WireLimits::default();
    let request = ARENA.with(|arena| {
        let mut arena = arena.try_borrow_mut().ok()?;
        if arena.invoked {
            return None;
        }
        // Any attempted invocation consumes this instance, including a failed
        // request. A host must not blindly retry an unknown result.
        arena.invoked = true;
        if request_ptr == 0
            || response_meta_ptr == 0
            || request_ptr == response_meta_ptr
            || request_len == 0
            || request_len as usize > limits.request_bytes
        {
            return None;
        }
        let descriptor = arena
            .allocations
            .iter()
            .find(|allocation| allocation.pointer == response_meta_ptr)?;
        if descriptor.bytes.len() != 8 {
            return None;
        }
        let request = arena
            .allocations
            .iter()
            .find(|allocation| allocation.pointer == request_ptr)?;
        if request.bytes.len() != request_len as usize {
            return None;
        }
        Some(request.bytes.to_vec())
    });
    let Some(request) = request else {
        return 2;
    };
    let Ok(library) = make_library() else {
        return 2;
    };
    let Some(spec) = library.spec().functions.get(entry_key as usize) else {
        return 2;
    };
    let Ok(arguments) = wire::decode_request(spec, &request, limits) else {
        return 2;
    };
    let result = library.invoke_task_body(entry_key, arguments, limits.invocation());
    let Ok((status, bytes)) = wire::encode_response(spec, result, limits) else {
        return 2;
    };
    let accepted = ARENA.with(|arena| {
        let mut arena = arena.try_borrow_mut().ok()?;
        let descriptor_index = arena
            .allocations
            .iter()
            .position(|allocation| allocation.pointer == response_meta_ptr)?;
        if bytes.is_empty() || bytes.len() > limits.response_bytes {
            return None;
        }
        let length = bytes.len() as u32;
        let bytes = bytes.into_boxed_slice();
        let pointer = bytes.as_ptr() as usize as u32;
        if pointer == 0 {
            return None;
        }
        arena.allocations.push(Allocation { pointer, bytes });
        let descriptor = &mut arena.allocations[descriptor_index].bytes;
        descriptor[..4].copy_from_slice(&pointer.to_le_bytes());
        descriptor[4..].copy_from_slice(&length.to_le_bytes());
        Some(())
    });
    if accepted.is_some() { status } else { 2 }
}

pub fn invoke_typed(
    make_library: fn() -> NodeResult<GuestLibrary>,
    entry_key: u32,
    request_ptr: u32,
    request_len: u32,
    response_meta_ptr: u32,
) -> i32 {
    let limits = crate::typed::wire::WireLimits::default();
    let request = ARENA.with(|arena| {
        let mut arena = arena.try_borrow_mut().ok()?;
        if arena.invoked {
            return None;
        }
        // Any attempted invocation consumes this instance, including a failed
        // request. A host must not blindly retry an unknown result.
        arena.invoked = true;
        if request_ptr == 0
            || response_meta_ptr == 0
            || request_ptr == response_meta_ptr
            || request_len == 0
            || request_len as usize > limits.request_bytes
        {
            return None;
        }
        let descriptor = arena
            .allocations
            .iter()
            .find(|allocation| allocation.pointer == response_meta_ptr)?;
        if descriptor.bytes.len() != 8 {
            return None;
        }
        let request = arena
            .allocations
            .iter()
            .find(|allocation| allocation.pointer == request_ptr)?;
        if request.bytes.len() != request_len as usize {
            return None;
        }
        Some(request.bytes.to_vec())
    });
    let Some(request) = request else {
        return 2;
    };
    let Ok(library) = make_library() else {
        return 2;
    };
    let Some(spec) = library.spec().functions.get(entry_key as usize) else {
        return 2;
    };
    let Ok(arguments) = crate::typed::wire::decode_request(library.spec(), spec, &request, limits)
    else {
        return 2;
    };
    let result =
        library.invoke_typed_task_body(entry_key, arguments, crate::typed::DataLimits::default());
    let Ok((status, bytes)) =
        crate::typed::wire::encode_response(library.spec(), spec, result, limits)
    else {
        return 2;
    };
    let accepted = ARENA.with(|arena| {
        let mut arena = arena.try_borrow_mut().ok()?;
        let descriptor_index = arena
            .allocations
            .iter()
            .position(|allocation| allocation.pointer == response_meta_ptr)?;
        if bytes.is_empty() || bytes.len() > limits.response_bytes {
            return None;
        }
        let length = bytes.len() as u32;
        let bytes = bytes.into_boxed_slice();
        let pointer = bytes.as_ptr() as usize as u32;
        if pointer == 0 {
            return None;
        }
        arena.allocations.push(Allocation { pointer, bytes });
        let descriptor = &mut arena.allocations[descriptor_index].bytes;
        descriptor[..4].copy_from_slice(&pointer.to_le_bytes());
        descriptor[4..].copy_from_slice(&length.to_le_bytes());
        Some(())
    });
    if accepted.is_some() { status } else { 2 }
}
