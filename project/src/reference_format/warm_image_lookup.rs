//! ImageId 规范字符串键的预算化分配辅助。
use super::*;
use std::{fmt::Write, mem::size_of};

/// authorimage前缀和固定36字节UUID的临时key，也必须在format分配前付费。
pub(crate) fn image_key(id: ImageId, b: &mut Budget) -> Result<String> {
    let width = ImageId::PREFIX
        .len()
        .checked_add(1 + 36)
        .ok_or_else(|| budget("warm image key width"))?;
    let bytes = (width as u64)
        .checked_mul(2)
        .and_then(|n| n.checked_add(size_of::<String>() as u64 + 32))
        .ok_or_else(|| budget("warm image key allocation"))?;
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)?;
    let mut key = String::new();
    key.try_reserve_exact(width)
        .map_err(|_| budget("warm image key allocation failed"))?;
    write!(&mut key, "{id}").map_err(|_| invalid("warm image key formatting"))?;
    require(
        key.len() == width && key.capacity() <= 2 * width,
        "warm image key controlled capacity",
    )?;
    Ok(key)
}
