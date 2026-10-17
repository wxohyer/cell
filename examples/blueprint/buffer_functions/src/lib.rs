//! One actual tagged algorithm implementation for direct Rust and sealed WASM.
use cell_blueprint_function::{
    buffer::{BufferContext, Bytes},
    *,
};
use flate2::{Compression, GzBuilder, bufread::GzDecoder, write::GzEncoder};
use std::io::{self, Read, Write};
type Binary = Bytes;
type SmallUnsigned = u32;
type Binary32 = f32;
fn codec(error: io::Error) -> NodeError {
    if let Some(node) = error.get_ref().and_then(|e| e.downcast_ref::<NodeError>()) {
        node.clone()
    } else {
        NodeError::business("org.cell.buffer.codec", error.to_string())
    }
}
/// Produce actual deterministic gzip bytes through a bounded stream writer.
#[blueprint_function(
    id = "gzip",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    buffer = true,
    inputs(input(id = "input", max_bytes = 8388608)),
    parameters(
        level(id = "level", default = 6, min = 0, max = 9),
        limit(id = "limit", default = 8388608, min = 0, max = 8388608)
    ),
    outputs(output(id = "output", max_bytes = 8388608)),
    errors(codec(
        id = "codec",
        name = "压缩错误",
        description = "gzip编码或输入格式错误"
    ))
)]
pub fn gzip(
    ctx: &mut BufferContext<'_>,
    input: Binary,
    level: SmallUnsigned,
    limit: u32,
) -> NodeResult<Binary> {
    let (mut reader, writer) = ctx.io(&input, limit as usize)?;
    let mut encoder: GzEncoder<_> = GzBuilder::new()
        .mtime(0)
        .operating_system(255)
        .write(writer, Compression::new(level));
    io::copy(&mut reader, &mut encoder).map_err(codec)?;
    encoder.finish().map_err(codec)?.finish()
}
/// Decode actual gzip and check header/trailer/CRC through the same bounded API.
#[blueprint_function(
    id = "gunzip",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    buffer = true,
    inputs(input(id = "input", max_bytes = 8388608)),
    parameters(limit(id = "limit", default = 8388608, min = 0, max = 8388608)),
    outputs(output(id = "output", max_bytes = 8388608)),
    errors(codec(
        id = "codec",
        name = "解压错误",
        description = "gzip格式CRC与截断检查失败"
    ))
)]
pub fn gunzip(ctx: &mut BufferContext<'_>, input: Binary, limit: u32) -> NodeResult<Binary> {
    let (reader, mut writer) = ctx.io(&input, limit as usize)?;
    let mut decoder = GzDecoder::new(std::io::BufReader::new(reader));
    io::copy(&mut decoder, &mut writer).map_err(codec)?;
    // GzDecoder checks a single member's trailer on EOF. Reject remaining bytes
    // rather than silently accept a concatenated member or trailing garbage.
    let mut reader = decoder.into_inner();
    let mut trailing = [0u8; 1];
    if reader.read(&mut trailing).map_err(codec)? != 0 {
        return Err(NodeError::business(
            "org.cell.buffer.codec",
            "trailing gzip data",
        ));
    }
    writer.flush().map_err(codec)?;
    writer.finish()
}
/// Mixed tuple preserves resolved aliases and binary32 rounding in buffer calls.
#[blueprint_function(
    id = "byte_info",
    version = "1.0.0",
    pure,
    call = "task",
    deterministic,
    buffer = true,
    inputs(
        input(id = "input", max_bytes = 8388608),
        weight(id = "weight", default = 0.1)
    ),
    outputs(
        output(id = "output", max_bytes = 8388608),
        length(id = "length"),
        rounded(id = "rounded")
    ),
    errors(codec(id = "codec", name = "复制错误", description = "有限读写失败"))
)]
pub fn byte_info(
    ctx: &mut BufferContext<'_>,
    input: Binary,
    weight: Binary32,
) -> NodeResult<(Binary, u32, Binary32)> {
    let length = ctx.len(&input)?;
    let (mut reader, mut writer) = ctx.io(&input, length)?;
    io::copy(&mut reader, &mut writer).map_err(codec)?;
    Ok((writer.finish()?, length as u32, weight))
}
/// Encode a bounded author text as a new call-owned buffer.
#[blueprint_function(
    id = "from_utf8",
    version = "1.0.0",
    name = "文本转字节",
    pure,
    call = "task",
    deterministic,
    buffer = true,
    inputs(text(id = "text", default = "Hello，Cell 函数库！", max_bytes = 8192)),
    outputs(output(id = "output", max_bytes = 8192))
)]
pub fn from_utf8(ctx: &mut BufferContext<'_>, text: String) -> NodeResult<Binary> {
    let output = ctx.create(text.len())?;
    ctx.write(&output, text.as_bytes())?;
    ctx.seal(&output)?;
    Ok(output)
}
/// Decode only bounded valid UTF-8, preserving Unicode and rejecting invalid bytes.
#[blueprint_function(
    id = "to_utf8",
    version = "1.0.0",
    name = "字节转文本",
    pure,
    call = "task",
    deterministic,
    buffer = true,
    inputs(data(id = "input", max_bytes = 8192)),
    outputs(text(id = "text", max_bytes = 8192)),
    errors(codec(
        id = "codec",
        name = "文本编码错误",
        description = "字节流不是合法UTF-8"
    ))
)]
pub fn to_utf8(ctx: &mut BufferContext<'_>, data: Binary) -> NodeResult<String> {
    let length = ctx.len(&data)?;
    let mut bytes = vec![0; length];
    ctx.read(&data, 0, &mut bytes)?;
    String::from_utf8(bytes)
        .map_err(|_| NodeError::business("org.cell.buffer.codec", "invalid UTF-8"))
}
blueprint_library! {id:"org.cell.buffer",namespace:"d82fd7a6-1929-4f25-b385-80a8a40a9f16",version:"1.0.0",name:"有限字节流",category:"字节流",description:"真实gzip与有限流式读写",guest:true,profile:"cell.buffer.v1",functions:[gzip,gunzip,byte_info,from_utf8,to_utf8]}
