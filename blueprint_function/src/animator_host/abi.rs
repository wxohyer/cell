//! Every address must name an exact allocation in this fresh instance arena.
use super::*;
use crate::step_arena::{StepAllocation, alloc_in_step_arena, write_step_response};
use std::cell::RefCell;
struct Arena {
    allocations: Vec<StepAllocation>,
    started: bool,
    done: bool,
    entry: u32,
    input: u32,
    len: u32,
    reply: u32,
    desc: u32,
    call: Option<GuestCall>,
    spec: Option<CallableSpec>,
}
thread_local! {static ARENA:RefCell<Arena>=const{RefCell::new(Arena{allocations:Vec::new(),started:false,done:false,entry:0,input:0,len:0,reply:0,desc:0,call:None,spec:None})};}
pub fn allocate(n: u32) -> u32 {
    ARENA.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else {
            return 0;
        };
        let started = a.started;
        alloc_in_step_arena(&mut a.allocations, started, n)
    })
}
fn execute(
    a: &mut Arena,
    make: fn() -> NodeResult<GuestLibrary>,
    e: u32,
    p: u32,
    n: u32,
    r: u32,
    l: u32,
    d: u32,
) -> NodeResult<i32> {
    if a.done {
        return Err(invalid());
    }
    let reply = if !a.started {
        a.started = true;
        if a.allocations.len() != 3
            || a.allocations
                .iter()
                .filter(|x| x.ptr != p && x.ptr != d)
                .any(|x| x.bytes.len() != 16)
            || p == 0
            || d == 0
            || p == d
            || r != 0
            || l != 0
        {
            return Err(invalid());
        }
        let descriptor = a
            .allocations
            .iter()
            .find(|x| x.ptr == d)
            .ok_or_else(invalid)?;
        if descriptor.bytes.len() != 8 {
            return Err(invalid());
        }
        let input = a
            .allocations
            .iter()
            .find(|x| x.ptr == p)
            .ok_or_else(invalid)?;
        if input.bytes.len() != n as usize {
            return Err(invalid());
        }
        let library = make()?;
        let spec = library
            .spec()
            .functions
            .get(e as usize)
            .ok_or_else(invalid)?
            .clone();
        let args = decode_request(&spec, &input.bytes, WireLimits::default())?;
        a.call = Some(GuestCall::start(&library, e, args)?);
        a.spec = Some(spec);
        a.entry = e;
        a.input = p;
        a.len = n;
        a.desc = d;
        None
    } else {
        if (e, p, n, d) != (a.entry, a.input, a.len, a.desc)
            || l != 16
            || r == 0
            || r == p
            || r == d
            || a.reply != 0 && a.reply != r
        {
            return Err(invalid());
        }
        let reply = a
            .allocations
            .iter()
            .find(|x| x.ptr == r)
            .ok_or_else(invalid)?;
        if reply.bytes.len() != 16 {
            return Err(invalid());
        }
        a.reply = r;
        Some(HostAnimatorReply::decode(&reply.bytes)?)
    };
    let (status, bytes) = match a.call.as_mut().ok_or_else(invalid)?.step(reply)? {
        GuestStep::Yield(request) => (2, request.encode().to_vec()),
        GuestStep::Ready(result) => {
            a.done = true;
            encode_response(
                a.spec.as_ref().ok_or_else(invalid)?,
                result,
                WireLimits::default(),
            )?
        }
    };
    write_step_response(&mut a.allocations, d, bytes).ok_or_else(invalid)?;
    Ok(status)
}
pub fn step(
    make: fn() -> NodeResult<GuestLibrary>,
    e: u32,
    p: u32,
    n: u32,
    r: u32,
    l: u32,
    d: u32,
) -> i32 {
    ARENA.with(|a| {
        let Ok(mut a) = a.try_borrow_mut() else {
            return -1;
        };
        match execute(&mut a, make, e, p, n, r, l, d) {
            Ok(status) => status,
            Err(_) => {
                a.done = true;
                a.call = None;
                -1
            }
        }
    })
}
