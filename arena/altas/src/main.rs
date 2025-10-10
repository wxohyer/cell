mod gradient;

fn main() -> anyhow::Result<()> {
    env_logger::init();
    pollster::block_on(gradient::generate_gradients())
}
