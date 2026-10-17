//! One fresh cooperative guest inside the dedicated helper. C1 owns the wall
//! deadline, cancellation, process slot and actual reap; no second queue exists.
use crate::{
    ValidatedModule, controlled_host as host,
    native::{NativeError, NativeErrorKind},
    process_protocol as p,
};
use cell_blueprint_function::{animator_host, host_task, public_number_host};
use std::io::{Read, Write};
use wasmtime::{Config, Engine, Instance, Module, Store, StoreLimitsBuilder};
fn error(kind: NativeErrorKind, message: impl std::fmt::Display) -> NativeError {
    NativeError {
        kind,
        message: message.to_string().chars().take(4096).collect(),
        node_error: None,
    }
}
fn trap(error: wasmtime::Error) -> NativeError {
    let fuel = error.downcast_ref::<wasmtime::Trap>() == Some(&wasmtime::Trap::OutOfFuel);
    self::error(
        if fuel {
            NativeErrorKind::Fuel
        } else {
            NativeErrorKind::Trap
        },
        error,
    )
}
fn region(
    pointer: i32,
    length: usize,
    total: usize,
) -> Result<std::ops::Range<usize>, NativeError> {
    let start = pointer as u32 as usize;
    let end = start
        .checked_add(length)
        .filter(|end| *end <= total && *end <= u32::MAX as usize)
        .ok_or_else(|| error(NativeErrorKind::Abi, "Host Task memory range invalid"))?;
    if start == 0 || length == 0 {
        return Err(error(
            NativeErrorKind::Abi,
            "Host Task null/empty memory range",
        ));
    }
    Ok(start..end)
}
fn overlaps(a: &std::ops::Range<usize>, b: &std::ops::Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    module: &ValidatedModule,
    entry: u32,
    request: &[u8],
    context: host::Context,
    nonce: [u8; 16],
    input: &mut impl Read,
    output: &mut impl Write,
) -> Result<(i32, Vec<u8>), NativeError> {
    let binding = module
        .section()
        .entries
        .iter()
        .find(|e| e.entry_key == entry)
        .ok_or_else(|| error(NativeErrorKind::Abi, "Host Task entry missing"))?;
    let spec = module
        .section()
        .library
        .functions
        .iter()
        .find(|f| f.id == binding.function_id)
        .ok_or_else(|| error(NativeErrorKind::Abi, "Host Task callable missing"))?;
    let number_profile = module.section().profile == crate::section::PUBLIC_NUMBER_TASK_PROFILE;
    let animator_profile = module.section().profile == crate::section::ANIMATOR_TASK_PROFILE;
    if animator_profile {
        animator_host::decode_request(spec, request, Default::default())
    } else if number_profile {
        public_number_host::decode_request(spec, request, Default::default())
    } else {
        host_task::decode_request(spec, request, Default::default())
    }
    .map_err(|e| error(NativeErrorKind::Wire, e))?;
    let mut config = Config::new();
    config
        .wasm_features(wasmtime::WasmFeatures::all(), false)
        .wasm_features(crate::scalar_features(), true)
        .consume_fuel(true)
        .max_wasm_stack(512 * 1024)
        .memory_reservation(32 * 1024 * 1024)
        .memory_reservation_for_growth(0)
        .memory_guard_size(65536)
        .memory_init_cow(false);
    let engine = Engine::new(&config).map_err(|e| error(NativeErrorKind::Compile, e))?;
    let compiled = Module::new(&engine, module.bytes().as_ref())
        .map_err(|e| error(NativeErrorKind::Compile, e))?;
    let mut store = Store::new(
        &engine,
        StoreLimitsBuilder::new()
            .memory_size(32 * 1024 * 1024)
            .table_elements(4096)
            .instances(1)
            .memories(1)
            .tables(1)
            .build(),
    );
    store.limiter(|limits| limits);
    store
        .set_fuel(10_000_000)
        .map_err(|e| error(NativeErrorKind::Budget, e))?;
    let instance = Instance::new(&mut store, &compiled, &[]).map_err(trap)?;
    let memory = instance
        .get_memory(&mut store, "memory")
        .ok_or_else(|| error(NativeErrorKind::Abi, "Host Task memory missing"))?;
    let version = instance
        .get_typed_func::<(), i32>(&mut store, "cell_abi_version")
        .map_err(trap)?;
    let alloc = instance
        .get_typed_func::<i32, i32>(&mut store, "cell_alloc")
        .map_err(trap)?;
    let step = instance
        .get_typed_func::<(i32, i32, i32, i32, i32, i32), i32>(&mut store, "cell_host_step")
        .map_err(trap)?;
    // Compilation/instantiation are covered by original preparation deadline.
    p::write_frame(&mut *output, p::Kind::Prepared, nonce, &[])
        .map_err(|e| error(NativeErrorKind::Abi, e))?;
    if version.call(&mut store, ()).map_err(trap)? != 1 {
        return Err(error(NativeErrorKind::Abi, "Host Task ABI version differs"));
    }
    let request_ptr = alloc.call(&mut store, request.len() as i32).map_err(trap)?;
    let descriptor_ptr = alloc.call(&mut store, 8).map_err(trap)?;
    let reply_ptr = alloc.call(&mut store, 16).map_err(trap)?;
    let request_range = region(request_ptr, request.len(), memory.data_size(&store))?;
    let descriptor_range = region(descriptor_ptr, 8, memory.data_size(&store))?;
    let reply_range = region(reply_ptr, 16, memory.data_size(&store))?;
    if overlaps(&request_range, &descriptor_range)
        || overlaps(&request_range, &reply_range)
        || overlaps(&descriptor_range, &reply_range)
    {
        return Err(error(
            NativeErrorKind::Abi,
            "Host Task allocator regions overlap",
        ));
    }
    memory
        .write(&mut store, request_range.start, request)
        .map_err(|e| error(NativeErrorKind::Abi, e))?;
    let mut session = host::Session::new(context);
    let mut number_session = crate::controlled_number::Session::new(context, spec.clone());
    let mut animator_session = crate::controlled_animator::Session::new(context, spec.clone());
    let mut reply_length = 0;
    loop {
        memory
            .write(&mut store, descriptor_range.start, &[0; 8])
            .map_err(|e| error(NativeErrorKind::Abi, e))?;
        let status = step
            .call(
                &mut store,
                (
                    entry as i32,
                    request_ptr,
                    request.len() as i32,
                    if reply_length == 0 { 0 } else { reply_ptr },
                    reply_length,
                    descriptor_ptr,
                ),
            )
            .map_err(trap)?;
        let bytes = memory.data(&store);
        let desc = &bytes[descriptor_range.clone()];
        let pointer = i32::from_le_bytes(desc[..4].try_into().unwrap());
        let length = u32::from_le_bytes(desc[4..].try_into().unwrap()) as usize;
        if length > p::MAX_CONTROL {
            return Err(error(
                NativeErrorKind::Budget,
                "Host Task result length exceeds bound",
            ));
        }
        let response_range = region(pointer, length, bytes.len())?;
        if overlaps(&response_range, &request_range)
            || overlaps(&response_range, &descriptor_range)
            || overlaps(&response_range, &reply_range)
        {
            return Err(error(
                NativeErrorKind::Abi,
                "Host Task result aliases input/descriptor/reply",
            ));
        }
        if status == 2 {
            if animator_profile {
                let request = animator_session
                    .guest_request(&bytes[response_range])
                    .map_err(|e| error(NativeErrorKind::Abi, e))?;
                p::write_frame(
                    &mut *output,
                    p::Kind::AnimatorRequest,
                    nonce,
                    &request.encode(),
                )
                .map_err(|e| error(NativeErrorKind::Abi, e))?;
                let body = p::read_fixed::<{ crate::controlled_animator::REPLY_BYTES }>(
                    &mut *input,
                    p::Kind::AnimatorReply,
                    nonce,
                )
                .map_err(|e| error(NativeErrorKind::Abi, e))?;
                let reply = crate::controlled_animator::Response::decode(&request, &body)
                    .map_err(|e| error(NativeErrorKind::Abi, e))?;
                // Even a typed parent refusal reaches the real SDK state once.
                // The parent retains its original failure through actual reap.
                memory
                    .write(&mut store, reply_range.start, reply.guest_bytes())
                    .map_err(|e| error(NativeErrorKind::Abi, e))?;
            } else if number_profile {
                let request = number_session
                    .guest_request(&bytes[response_range])
                    .map_err(|e| error(NativeErrorKind::Abi, e))?;
                p::write_frame(
                    &mut *output,
                    p::Kind::NumberRequest,
                    nonce,
                    &request.encode(),
                )
                .map_err(|e| error(NativeErrorKind::Abi, e))?;
                let body = p::read_fixed::<{ crate::controlled_number::REPLY_BYTES }>(
                    &mut *input,
                    p::Kind::NumberReply,
                    nonce,
                )
                .map_err(|e| error(NativeErrorKind::Abi, e))?;
                let reply = crate::controlled_number::Response::decode(&request, &body)
                    .map_err(|e| error(NativeErrorKind::Abi, e))?;
                // Even a typed parent refusal reaches the real SDK state once.
                // The parent retains its original failure through actual reap.
                memory
                    .write(&mut store, reply_range.start, reply.guest_bytes())
                    .map_err(|e| error(NativeErrorKind::Abi, e))?;
            } else {
                let host_request = session
                    .guest_request(&bytes[response_range])
                    .map_err(|e| error(NativeErrorKind::Abi, e))?;
                p::write_frame(
                    &mut *output,
                    p::Kind::HostRequest,
                    nonce,
                    &host_request.encode(),
                )
                .map_err(|e| error(NativeErrorKind::Abi, e))?;
                // Cooperative yield: no guest instruction runs while waiting. The
                // original C1 execution wall still runs and can kill/reap this child.
                let body =
                    p::read_fixed::<{ host::REPLY_BYTES }>(&mut *input, p::Kind::HostReply, nonce)
                        .map_err(|e| error(NativeErrorKind::Abi, e))?;
                let reply = host::Response::decode(&host_request, &body)
                    .map_err(|e| error(NativeErrorKind::Abi, e))?;
                if !reply
                    .accepted()
                    .map_err(|e| error(NativeErrorKind::Abi, e))?
                {
                    return Err(error(
                        NativeErrorKind::Abi,
                        "parent denied progress request",
                    ));
                }
                memory
                    .write(&mut store, reply_range.start, reply.guest_bytes())
                    .map_err(|e| error(NativeErrorKind::Abi, e))?;
            }
            reply_length = 16;
        } else {
            let response = bytes[response_range].to_vec();
            let checked = if animator_profile {
                animator_host::decode_response(spec, status, &response, Default::default())
            } else if number_profile {
                public_number_host::decode_response(spec, status, &response, Default::default())
            } else {
                host_task::decode_response(spec, status, &response, Default::default())
            };
            match checked {
                Ok(_) => {}
                Err(e) if e.kind() == cell_blueprint_function::NodeErrorKind::Business => {}
                Err(e) => return Err(error(NativeErrorKind::Wire, e)),
            }
            return Ok((status, response));
        }
    }
}
