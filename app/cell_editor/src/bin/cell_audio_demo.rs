//! Explicit generator; ordinary editor startup never creates demo projects.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args_os().skip(1);
    let output = arguments.next().ok_or("用法：cell_audio_demo <输出目录>")?;
    if arguments.next().is_some() {
        return Err("用法：cell_audio_demo <输出目录>".into());
    }
    let path = pollster::block_on(cell_editor::audio_demo::generate_audio_demo(
        std::path::Path::new(&output),
    ))?;
    println!("{}", path.display());
    println!("已保存并重开核对。打开 Main.scene：球形标记为 3D 单次铃声，方块标记为 2D 循环音乐。");
    println!("选择实体编辑声音组件；运行场景听音，输出面板查看 audio.ended 的 serial/reason。");
    Ok(())
}
#[cfg(target_arch = "wasm32")]
fn main() {
    panic!("音频 Demo 工程生成器需要原生 Project Provider");
}
