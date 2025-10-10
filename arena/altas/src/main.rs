mod gradient;
mod sdf;

async fn run() -> anyhow::Result<()> {
    //生成渐变图
    gradient::generate_gradients().await?;
    //生成SDF图
    sdf::generate_sdfs().await?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    env_logger::init();
    pollster::block_on(run())
}
