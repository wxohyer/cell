// 渲染资产生成入口，依次调度渐变纹理和 SDF 纹理两个子模块。
mod atlas;
mod gradient;
mod sdf;
mod ui_assets;

/// 生成所有需要的贴图。该函数在 `main` 中被阻塞执行。
async fn run() -> anyhow::Result<()> {
    gradient::generate_gradients().await?;
    sdf::generate_sdfs().await?;
    ui_assets::generate_ui_assets().await?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    // 允许通过 `RUST_LOG` 控制日志级别，便于调试资源输出。
    env_logger::init();
    pollster::block_on(run())
}
