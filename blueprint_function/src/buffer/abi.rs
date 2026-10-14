//! Stack-local buffer context. Strict imports own this invocation's transport.
use super::*;
#[link(wasm_import_module = "cell.buffer.v1")]
unsafe extern "C" {
    #[link_name = "control_len"]
    fn host_control_len() -> i32;
    #[link_name = "control_read"]
    fn host_control_read(dst: i32, capacity: i32) -> i32;
    #[link_name = "input_len"]
    fn host_input_len(slot: i32) -> i32;
    #[link_name = "input_read"]
    fn host_input_read(slot: i32, offset: i32, dst: i32, length: i32) -> i32;
    #[link_name = "output_create"]
    fn host_output_create(capacity: i32) -> i32;
    #[link_name = "output_write"]
    fn host_output_write(slot: i32, src: i32, length: i32) -> i32;
    #[link_name = "output_seal"]
    fn host_output_seal(slot: i32) -> i32;
    #[link_name = "complete"]
    fn host_complete(status: i32, src: i32, length: i32) -> i32;
}
fn accepted(value: i32) -> NodeResult<usize> {
    usize::try_from(value).map_err(|_| budget("buffer Host import rejected operation"))
}
pub(crate) fn read_control(limits: BufferLimits) -> NodeResult<Vec<u8>> {
    let len = accepted(unsafe { host_control_len() })?;
    if len == 0 || len > limits.control_bytes {
        return Err(budget("control length exceeds limit"));
    }
    let mut bytes = vec![0; len];
    if accepted(unsafe { host_control_read(bytes.as_mut_ptr() as usize as i32, len as i32) })?
        != len
    {
        return Err(NodeError::invalid_input("control copy length mismatch"));
    }
    Ok(bytes)
}
pub(crate) fn input_len(slot: u32) -> NodeResult<usize> {
    accepted(unsafe { host_input_len(slot as i32) })
}
pub(crate) fn read_input(slot: u32, offset: usize, dst: &mut [u8]) -> NodeResult<usize> {
    let n = accepted(unsafe {
        host_input_read(
            slot as i32,
            offset as i32,
            dst.as_mut_ptr() as usize as i32,
            dst.len() as i32,
        )
    })?;
    if n != dst.len() {
        return Err(NodeError::invalid_input("input copy length mismatch"));
    }
    Ok(n)
}
pub(crate) fn create_output(capacity: usize) -> NodeResult<u32> {
    let slot = accepted(unsafe { host_output_create(capacity as i32) })?;
    if slot == 0 || slot > 256 {
        return Err(NodeError::invalid_output("invalid Host output slot"));
    }
    Ok(slot as u32)
}
pub(crate) fn write_output(slot: u32, bytes: &[u8]) -> NodeResult<()> {
    if accepted(unsafe {
        host_output_write(
            slot as i32,
            bytes.as_ptr() as usize as i32,
            bytes.len() as i32,
        )
    })? != 0
    {
        return Err(NodeError::invalid_output("output write status mismatch"));
    }
    Ok(())
}
pub(crate) fn seal_output(slot: u32) -> NodeResult<()> {
    if accepted(unsafe { host_output_seal(slot as i32) })? != 0 {
        return Err(NodeError::invalid_output("output seal status mismatch"));
    }
    Ok(())
}
pub fn invoke(make_library: fn() -> NodeResult<crate::guest::GuestLibrary>, entry_key: u32) -> i32 {
    let result = (|| {
        let library = make_library()?;
        let callable = library.buffer_callable(entry_key)?;
        let (mut ctx, inputs) = BufferContext::for_guest(callable.spec())?;
        let NativeInvoker::BufferCompute(invoke) = callable.invoker else {
            return Err(NodeError::invalid_contract("wrong buffer invoker"));
        };
        let result = invoke(&inputs, &mut ctx);
        ctx.encode_result(callable.spec(), result)
    })();
    let Ok((status, control)) = result else {
        return 2;
    };
    if unsafe {
        host_complete(
            status,
            control.as_ptr() as usize as i32,
            control.len() as i32,
        )
    } != 0
    {
        2
    } else {
        status
    }
}
