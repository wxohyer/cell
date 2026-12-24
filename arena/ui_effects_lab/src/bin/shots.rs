//! 离屏截图：每特效一帧代表帧（云机 llvmpipe 可跑）。
//! 用法：cargo run --bin shots -- shots/   （截图不进 git，见 .gitignore）

use std::path::PathBuf;

use ui_effects_lab::{
    render::{Renderer, request_device},
    sim::{Effect, State},
};

const W: u32 = 1280;
const H: u32 = 800;

fn main() {
    let out_dir = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "shots".into()));
    std::fs::create_dir_all(&out_dir).expect("create shots dir");
    pollster::block_on(async {
        let (_, adapter, device, queue) = request_device(None).await;
        eprintln!("adapter: {:?}", adapter.get_info());
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = Renderer::new(&device, &queue, format);
        let names = [
            "1-jelly",
            "2-soft-drag",
            "3-rubberband",
            "4-corner-suck",
            "5-paper-crumple",
            "6-swipe-dissolve",
            "7-dust",
            "8-ash",
            "9-paper-crumple-demo",
            "10-crumple-dissolve",
        ];
        for (i, effect) in Effect::ALL.iter().enumerate() {
            // 日落卡面 + 一张 UI 卡面版 jelly 对照
            for art in [0.0f32, 1.0] {
                if art > 0.5 && i != 0 {
                    continue;
                }
                let mut state = State::preset(*effect, W as f32, H as f32);
                state.art = art;
                let pixels = render_once(&device, &queue, &mut renderer, &state, format).await;
                let suffix = if art > 0.5 { "-ui-card" } else { "" };
                let path = out_dir.join(format!("{}{}.png", names[i], suffix));
                write_png(&path, &pixels);
                eprintln!("wrote {}", path.display());
            }
        }
        // 揉纸 demo 代表帧：成团停顿（t=0.95s）与飞行中段（t=1.45s）
        for (name, t) in [
            ("9-paper-crumple-demo-ball", 0.95f32),
            ("9-paper-crumple-demo-fly", 1.45),
        ] {
            let mut state = State::preset(Effect::PaperCrumpleDemo, W as f32, H as f32);
            state.progress = t / ui_effects_lab::sim::CRUMPLE_TOTAL;
            let pixels = render_once(&device, &queue, &mut renderer, &state, format).await;
            let path = out_dir.join(format!("{name}.png"));
            write_png(&path, &pixels);
            eprintln!("wrote {}", path.display());
        }
        // 揉团消解代表帧：成团停顿（t=1.05s）与消解中段（t=1.80s，余烬颗粒）
        for (name, t) in [
            ("10-crumple-dissolve-ball", 1.05f32),
            ("10-crumple-dissolve-ember", 1.80),
        ] {
            let mut state = State::preset(Effect::CrumpleDissolve, W as f32, H as f32);
            state.progress = t / ui_effects_lab::sim::CRUMPLE_DISSOLVE_TOTAL;
            let pixels = render_once(&device, &queue, &mut renderer, &state, format).await;
            let path = out_dir.join(format!("{name}.png"));
            write_png(&path, &pixels);
            eprintln!("wrote {}", path.display());
        }
        // 法线柔和对照：同一成团帧，硬法线（柔和=0/半径=1/包裹=0）vs 默认柔和
        for (name, smooth, radius, wrap) in [
            (
                "9-paper-crumple-demo-ball-flat-normal",
                0.0f32,
                1.0f32,
                0.0f32,
            ),
            ("9-paper-crumple-demo-ball-smooth-normal", 0.88, 4.0, 0.45),
        ] {
            let mut state = State::preset(Effect::PaperCrumpleDemo, W as f32, H as f32);
            state.progress = 0.95 / ui_effects_lab::sim::CRUMPLE_TOTAL;
            state.params[9] = smooth;
            state.params[10] = radius;
            state.params[11] = wrap;
            let pixels = render_once(&device, &queue, &mut renderer, &state, format).await;
            let path = out_dir.join(format!("{name}.png"));
            write_png(&path, &pixels);
            eprintln!("wrote {}", path.display());
        }
        // 网格密度对照：32 列粗网格 vs 96 列细网格（同一时刻）
        for (name, cols) in [
            ("9-paper-crumple-demo-mesh32", 32.0f32),
            ("9-paper-crumple-demo-mesh96", 96.0),
        ] {
            let mut state = State::preset(Effect::PaperCrumpleDemo, W as f32, H as f32);
            state.progress = 0.62 / ui_effects_lab::sim::CRUMPLE_TOTAL;
            state.params[4] = cols;
            let pixels = render_once(&device, &queue, &mut renderer, &state, format).await;
            let path = out_dir.join(format!("{name}.png"));
            write_png(&path, &pixels);
            eprintln!("wrote {}", path.display());
        }
        // 拖放图片卡面代表帧（合成渐变图验证纹理/cover 裁切）
        let (iw, ih) = (640u32, 400u32);
        let mut rgba = Vec::with_capacity((iw * ih * 4) as usize);
        for y in 0..ih {
            for x in 0..iw {
                rgba.extend_from_slice(&[(x * 255 / iw) as u8, (y * 255 / ih) as u8, 200, 255]);
            }
        }
        renderer.set_image(&device, &queue, &rgba, iw, ih);
        let mut state = State::preset(Effect::Jelly, W as f32, H as f32);
        state.art = 2.0;
        state.image_aspect = iw as f32 / ih as f32;
        let pixels = render_once(&device, &queue, &mut renderer, &state, format).await;
        let path = out_dir.join("1-jelly-image.png");
        write_png(&path, &pixels);
        eprintln!("wrote {}", path.display());
    });
}

async fn render_once(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    renderer: &mut Renderer,
    state: &State,
    format: wgpu::TextureFormat,
) -> Vec<u8> {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("shot"),
        size: wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    renderer.render(device, queue, &view, state, W, H);

    let bytes_per_row = (W * 4).div_ceil(256) * 256;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (bytes_per_row * H) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(H),
            },
        },
        wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(std::iter::once(encoder.finish()));
    let slice = buffer.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    rx.recv().expect("map channel").expect("map readback");
    let data = slice.get_mapped_range().expect("mapped range");
    let mut pixels = Vec::with_capacity((W * H * 4) as usize);
    for row in 0..H {
        let start = (row * bytes_per_row) as usize;
        pixels.extend_from_slice(&data[start..start + (W * 4) as usize]);
    }
    drop(data);
    buffer.unmap();
    pixels
}

fn write_png(path: &PathBuf, pixels: &[u8]) {
    let file = std::fs::File::create(path).expect("create png");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), W, H);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(pixels).expect("png data");
}
