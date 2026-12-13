//! 固定工具链下闭合原生容器的有界预留；不分配估计对象、不授存储信用。
use std::mem::size_of;

pub(crate) struct Native(pub(crate) u64);
impl Native {
    pub(crate) fn add(&mut self, bytes: u64) -> Option<()> {
        self.0 = self.0.checked_add(bytes)?;
        Some(())
    }
    pub(crate) fn text(&mut self, text: &str) -> Option<()> {
        // String::clone 复制 len，不复制源 String 的 spare capacity。
        self.add(u64::try_from(text.len()).ok()?.checked_add(32)?)
    }
    pub(crate) fn tree<K, V>(&mut self, count: usize) -> Option<()> {
        // 固定 Rust 1.100.1 的 BTree 节点 B=6：11个KV、12条子边；
        // 非root节点至少5个KV，因此非空节点数≤1+(len-1)/5。
        // 空map的Clone直接new_in，不克隆源可能持有的空leaf root。
        let count = u64::try_from(count).ok()?;
        let nodes = if count == 0 {
            0
        } else {
            1u64.checked_add((count - 1) / 5)?
        };
        let node = (size_of::<K>() as u64)
            .checked_add(size_of::<V>() as u64)?
            .checked_mul(11)?
            .checked_add(12 * size_of::<usize>() as u64)?
            .checked_add(256)?; // parent/len头、alignment和保守固定余量。
        self.add(nodes.checked_mul(node)?)
    }

    pub(crate) fn vector<T>(&mut self, count: usize) -> Option<()> {
        // 固定工具链Vec::clone只复制len个实际元素；不复制源spare capacity。
        self.add(
            u64::try_from(count)
                .ok()?
                .checked_mul(size_of::<T>() as u64)?
                .checked_add(size_of::<Vec<T>>() as u64)?
                .checked_add(256)?,
        )
    }
}
