//! Grid filtering regressions use real pixels, not shader source or draw-call counts.
//! `CELL_GRID_QUALITY_BASELINE=1` records the old renderer without quality assertions.
//! `CELL_GRID_QUALITY_OUTPUT=/path` also writes RGBA/PPM captures and measured metrics.
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_graphics::paint_image::ExternalImageId;
use math::{Point3, Vec2, Vec3, core::Mat4};
use render::{RenderContext, UiMeshRenderer, three_d::*};
use std::sync::Arc;

const WIDTH: u32 = 512;
const HEIGHT: u32 = 384;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

#[cfg(not(target_arch = "wasm32"))]
fn artifact_directory() -> Option<std::path::PathBuf> {
    std::env::var_os("CELL_GRID_QUALITY_OUTPUT").map(|value| {
        let path = std::path::PathBuf::from(value);
        if path.is_absolute() {
            path
        } else {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join(path)
        }
    })
}

struct Pixels {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Pixels {
    fn alpha(&self, x: i32, y: i32) -> f64 {
        assert!((0..self.width as i32).contains(&x));
        assert!((0..self.height as i32).contains(&y));
        self.rgba[((y as u32 * self.width + x as u32) * 4 + 3) as usize] as f64 / 255.
    }

    fn stroke_mass(&self, x: f64, y: f64, radius: i32) -> f64 {
        let x = x.round() as i32;
        let y = y.round() as i32;
        (-radius..=radius).map(|dx| self.alpha(x + dx, y)).sum()
    }

    fn vertical_stroke_mass(&self, x: f64, y: f64, radius: i32) -> f64 {
        let x = x.round() as i32;
        let y = y.round() as i32;
        (-radius..=radius).map(|dy| self.alpha(x, y + dy)).sum()
    }

    fn alpha_mae(&self, other: &Self) -> f64 {
        assert_eq!((self.width, self.height), (other.width, other.height));
        self.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.rgba.as_chunks::<4>().0.iter())
            .map(|(a, b)| a[3].abs_diff(b[3]) as f64)
            .sum::<f64>()
            / f64::from(self.width * self.height)
    }

    fn max_byte_difference(&self, other: &Self) -> u8 {
        assert_eq!((self.width, self.height), (other.width, other.height));
        self.rgba
            .iter()
            .zip(&other.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap()
    }

    fn max_alpha_difference(&self, other: &Self) -> u8 {
        assert_eq!((self.width, self.height), (other.width, other.height));
        self.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.rgba.as_chunks::<4>().0.iter())
            .map(|(a, b)| a[3].abs_diff(b[3]))
            .max()
            .unwrap()
    }

    fn capture(&self, name: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(directory) = artifact_directory() {
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join(format!("{name}.rgba")), &self.rgba).unwrap();
            let mut ppm = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
            for pixel in self.rgba.as_chunks::<4>().0 {
                ppm.extend_from_slice(&pixel[..3]);
            }
            std::fs::write(directory.join(format!("{name}.ppm")), ppm).unwrap();
        }
        #[cfg(target_arch = "wasm32")]
        let _ = name;
    }
}

async fn context() -> RenderContext<'static> {
    let descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    #[cfg(target_arch = "wasm32")]
    let descriptor = wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..descriptor
    };
    let instance = Arc::new(wgpu::Instance::new(descriptor));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .expect("grid quality requires an actual GPU adapter");
    report(&format!("adapter = {:?}", adapter.get_info()));
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..Default::default()
        })
        .await
        .expect("grid quality requires an actual GPU device");
    RenderContext::new(instance, device, queue, None, None)
}

fn report(message: &str) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_test::console_log!("{}", message);
    #[cfg(not(target_arch = "wasm32"))]
    {
        eprintln!("{message}");
        if let Some(directory) = artifact_directory() {
            use std::io::Write;
            std::fs::create_dir_all(&directory).unwrap();
            writeln!(
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(directory.join("metrics.txt"))
                    .unwrap(),
                "{message}"
            )
            .unwrap();
        }
    }
}

fn baseline() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return std::env::var("CELL_GRID_QUALITY_BASELINE").as_deref() == Ok("1");
    #[cfg(target_arch = "wasm32")]
    false
}

fn quality(condition: bool, message: &str, failures: &mut Vec<String>) {
    if !condition {
        report(&format!("quality failure: {message}"));
        failures.push(message.to_owned());
    }
}

struct Harness<'a> {
    ctx: &'a RenderContext<'static>,
    registry: UiMeshRenderer,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    clear: [f64; 4],
}

impl<'a> Harness<'a> {
    fn new(ctx: &'a RenderContext<'static>) -> Self {
        let renderer = StaticSceneRenderer::new(ctx, StaticSceneLimits::default());
        let view = StaticSceneView::new(&renderer, StaticViewLimits::default());
        Self {
            ctx,
            registry: UiMeshRenderer::new_with_format(ctx, FORMAT),
            renderer,
            view,
            clear: [0.; 4],
        }
    }

    async fn render(
        &mut self,
        camera: StaticCamera,
        environment: StaticEnvironment,
        dpr: u32,
    ) -> Pixels {
        let (width, height) = (WIDTH * dpr, HEIGHT * dpr);
        let id = ExternalImageId::new();
        let target = self
            .registry
            .external_images_mut()
            .create_target(id, width, height, FORMAT)
            .unwrap();
        let mut commands =
            self.ctx
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("editor grid filtering quality"),
                });
        self.renderer
            .encode_with_environment(
                &mut self.view,
                &mut commands,
                &target,
                camera,
                self.clear,
                &environment,
            )
            .unwrap();
        if !environment.studio {
            assert_eq!(self.view.stats().instances, 0);
            assert_eq!(
                self.view.stats().environment_draw_calls,
                1 + usize::from(environment.sky)
            );
        }
        let buffer = self.ctx.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("editor grid filtering RGBA readback"),
            size: u64::from(width * height * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        commands.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: target.texture(),
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.ctx.queue().submit(Some(commands.finish()));
        let (tx, rx) = flume::bounded(1);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                tx.send(result).unwrap();
            });
        #[cfg(not(target_arch = "wasm32"))]
        self.ctx
            .device()
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .expect("grid readback timed out");
        rx.recv_async().await.unwrap().unwrap();
        let rgba = buffer
            .slice(..)
            .get_mapped_range()
            .expect("GPU readback range must be mapped")
            .to_vec();
        buffer.unmap();
        if environment.sky {
            assert!(rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        }
        self.registry.external_images_mut().unregister(id);
        Pixels {
            width,
            height,
            rgba,
        }
    }
}

fn environment() -> StaticEnvironment {
    StaticEnvironment {
        studio: false,
        studio_shadows: false,
        sky: false,
        grid: true,
        plane_fill: false,
        axes: None,
        plane: GridPlane::Xz,
        spacing: 1.,
        fade_distance: 500.,
        logical_size: Vec2::new(WIDTH as f32, HEIGHT as f32),
    }
}

/// Exact top orthographic projection; the plane is one metre beyond near, with a
/// 1000 m depth range. This avoids perspective and fade variation in AA measurements.
fn orthographic(half_height: f32, origin: [f64; 3]) -> StaticCamera {
    StaticCamera {
        view_projection: [
            [HEIGHT as f32 / WIDTH as f32 / half_height, 0., 0., 0.],
            [0., 0., -0.001, 0.],
            [0., 1. / half_height, 0., 0.],
            [0., 0., 0.001, 1.],
        ],
        origin,
        forward: [0., -1., 0.],
    }
}

fn rotated_orthographic(angle: f64, origin: [f64; 3]) -> StaticCamera {
    let mut camera = orthographic(3., origin);
    let (sin, cos) = angle.sin_cos();
    let sx = camera.view_projection[0][0];
    let sy = camera.view_projection[2][1];
    camera.view_projection[0] = [cos as f32 * sx, -sin as f32 * sy, 0., 0.];
    camera.view_projection[2] = [sin as f32 * sx, cos as f32 * sy, 0., 0.];
    camera
}

fn perspective(eye: [f32; 3]) -> StaticCamera {
    let matrix = Mat4::perspective_rh(0.8, WIDTH as f32 / HEIGHT as f32, 0.1, 1000.).mul_mat4(
        &Mat4::look_at_rh(
            Point3::new(eye[0], eye[1], eye[2]),
            Point3::new(0., 0., 0.),
            Vec3::Y,
        ),
    );
    let length = f64::from(eye[0])
        .hypot(f64::from(eye[1]))
        .hypot(f64::from(eye[2]));
    StaticCamera {
        view_projection: matrix.to_cols_array_2d(),
        origin: [0.; 3],
        forward: eye.map(|value| -f64::from(value) / length),
    }
}

fn projected(camera: StaticCamera, point: [f64; 3]) -> [f64; 2] {
    let input = [point[0], point[1], point[2], 1.];
    let clip: [f64; 4] = std::array::from_fn(|row| {
        (0..4)
            .map(|col| f64::from(camera.view_projection[col][row]) * input[col])
            .sum()
    });
    [
        (clip[0] / clip[3] * 0.5 + 0.5) * f64::from(WIDTH) - 0.5,
        (0.5 - clip[1] / clip[3] * 0.5) * f64::from(HEIGHT) - 0.5,
    ]
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
async fn editor_grid_filtering_quality() {
    let ctx = context().await;
    let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
    let mut harness = Harness::new(&ctx);
    let mut failures = Vec::new();
    let settings = environment();
    report(&format!("baseline_mode = {}", baseline()));

    // A: human-review captures complement the measured filtering assertions below.
    for (name, camera) in [
        ("perspective", perspective([4., 2., 4.])),
        ("grazing", perspective([0., 0.75, 8.])),
    ] {
        let pixels = harness
            .render(
                camera,
                StaticEnvironment {
                    sky: true,
                    ..settings
                },
                1,
            )
            .await;
        pixels.capture(name);
        quality(
            pixels.rgba.as_chunks::<4>().0.iter().any(|p| p[0] > 50),
            "gallery contains no visible scene",
            &mut failures,
        );
    }
    for (name, standard, plane) in [
        ("orthographic-top", StandardView::Top, GridPlane::Xz),
        ("orthographic-front", StandardView::Front, GridPlane::Xy),
        ("orthographic-right", StandardView::Right, GridPlane::Yz),
    ] {
        let mut orbit = OrbitCamera::default();
        orbit.set_standard_view(standard);
        let camera = orbit
            .camera_with_minimum_far(settings.logical_size, 1000.)
            .unwrap();
        let pixels = harness
            .render(
                camera,
                StaticEnvironment {
                    sky: true,
                    plane,
                    ..settings
                },
                1,
            )
            .await;
        pixels.capture(name);
    }

    // B: two practically identical requested view scales straddling a decade must
    // not replace the entire grid. Holding the camera fixed isolates the LOD change.
    for decade in [-2, 0, 2] {
        let scale = 10_f64.powi(decade);
        let threshold = f64::from(HEIGHT) * scale / (0.94 * 18.);
        let camera = orthographic((3. * scale) as f32, [20.25 * scale, 0., 20.5 * scale]);
        let mut pair = Vec::new();
        for (name, factor) in [("before", 0.99999), ("after", 1.00001)] {
            let mut lod = StaticEnvironment::editor(settings.logical_size, threshold * factor);
            lod.sky = false;
            let pixels = harness.render(camera, lod, 1).await;
            pixels.capture(&format!("decade-{decade}-{name}"));
            report(&format!(
                "decade={decade} {name} spacing={:.12}",
                lod.spacing
            ));
            pair.push(pixels);
        }
        let mae = pair[0].alpha_mae(&pair[1]);
        report(&format!("decade={decade} alpha_mae_bytes={mae:.6}"));
        quality(
            mae < 1.,
            &format!("decade {decade} changes alpha abruptly: MAE {mae:.6}/255"),
            &mut failures,
        );
    }

    // A sparse coarse line can jump at a decade while contributing almost nothing
    // to the full-frame MAE. Twenty world units per pixel makes the departing level
    // density-limited; the next coarse level must not appear at full intensity.
    let dense_camera = orthographic(HEIGHT as f32 * 10., [1000.25, 0., 300.5]);
    let mut dense_pair = Vec::new();
    for (name, factor) in [("before", 0.99999), ("after", 1.00001)] {
        let pixels = harness
            .render(
                dense_camera,
                StaticEnvironment {
                    spacing: 10. * factor,
                    ..settings
                },
                1,
            )
            .await;
        pixels.capture(&format!("dense-decade-{name}"));
        dense_pair.push(pixels);
    }
    let dense_max_delta = dense_pair[0].max_alpha_difference(&dense_pair[1]);
    report(&format!(
        "dense_decade_max_alpha_delta_bytes={dense_max_delta} alpha_mae_bytes={:.6}",
        dense_pair[0].alpha_mae(&dense_pair[1])
    ));
    quality(
        dense_max_delta < 2,
        &format!("dense decade coarse line jumps: max alpha delta {dense_max_delta}/255"),
        &mut failures,
    );

    // Local screen density, not just the global requested spacing, must retain
    // an ordinary and a major lattice. At 10 m/px the original 1/10 m pair is
    // unresolved; the visible 100/1000 m pair must take over both line families.
    let far_origin = [4000.25, 0., 5000.5];
    let far_pixels = harness
        .render(orthographic(HEIGHT as f32 * 5., far_origin), settings, 1)
        .await;
    far_pixels.capture("far-secondary-lattice");
    let sample_x = f64::from(WIDTH) * 0.5 - 0.5 + (4350. - far_origin[0]) / 10.;
    let sample_mass = |z: f64| {
        let y = f64::from(HEIGHT) * 0.5 - 0.5 - (z - far_origin[2]) / 10.;
        far_pixels.vertical_stroke_mass(sample_x, y, 2)
    };
    let secondary: Vec<f64> = [4900., 5100., 5200., 5900., 6100.]
        .into_iter()
        .map(sample_mass)
        .collect();
    let major: Vec<f64> = [5000., 6000.].into_iter().map(sample_mass).collect();
    let gap = sample_mass(5150.);
    let secondary_min = secondary.iter().copied().fold(f64::INFINITY, f64::min);
    let secondary_max = secondary.iter().copied().fold(0., f64::max);
    let major_min = major.iter().copied().fold(f64::INFINITY, f64::min);
    report(&format!(
        "far_secondary_masses={secondary:?} far_major_masses={major:?} far_gap_mass={gap:.6}"
    ));
    quality(
        secondary_min > 0.10,
        &format!("far field loses secondary grid lines: min mass {secondary_min:.6}"),
        &mut failures,
    );
    quality(
        major_min > secondary_max * 1.5,
        "far field no longer distinguishes major and secondary lines",
        &mut failures,
    );
    quality(
        gap < secondary_min * 0.15 + 0.005,
        &format!("far field fills the gaps instead of retaining a lattice: {gap:.6}"),
        &mut failures,
    );

    // Changing the actual screen footprint crosses a local LOD decade even when
    // the requested spacing remains fixed. Requiring visible pixels also prevents
    // the old global-only renderer's empty output from trivially passing max delta.
    let mut local_pair = Vec::new();
    let mut local_visible_counts = Vec::new();
    for (name, factor) in [("before", 0.99999), ("after", 1.00001)] {
        let units_per_pixel = 1000. / 18. * factor;
        let camera = orthographic(
            (f64::from(HEIGHT) * units_per_pixel * 0.5) as f32,
            [20000.25, 0., 30000.5],
        );
        let pixels = harness.render(camera, settings, 1).await;
        pixels.capture(&format!("local-footprint-decade-{name}"));
        local_visible_counts.push(
            pixels
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 8)
                .count(),
        );
        local_pair.push(pixels);
    }
    let local_max_delta = local_pair[0].max_alpha_difference(&local_pair[1]);
    report(&format!(
        "local_footprint_decade_max_alpha_delta_bytes={local_max_delta} visible_pixels={local_visible_counts:?}"
    ));
    quality(
        local_visible_counts.iter().all(|count| *count > 500),
        "local footprint decade fixture has no visible grid to compare",
        &mut failures,
    );
    quality(
        local_max_delta < 2,
        &format!("local footprint decade jumps: max alpha delta {local_max_delta}/255"),
        &mut failures,
    );

    // C/D: integrate one isolated minor line across eight subpixel phases. A
    // darker-but-still-unstable grid cannot pass either relative stability or mass.
    let units_per_logical_pixel = 6. / f64::from(HEIGHT);
    let mut phase_masses = [Vec::<f64>::new(), Vec::<f64>::new()];
    for dpr in [1, 2] {
        for phase in 0..8 {
            let origin_x = 20.03125 + phase as f64 / 8. * units_per_logical_pixel;
            let camera = orthographic(3., [origin_x, 0., 20.125]);
            let pixels = harness.render(camera, settings, dpr).await;
            if phase == 0 || phase == 4 {
                pixels.capture(&format!("subpixel-dpr{dpr}-phase{phase}"));
            }
            let x = f64::from(WIDTH * dpr) * 0.5
                + (21. - origin_x) / units_per_logical_pixel * f64::from(dpr)
                - 0.5;
            let y = f64::from((HEIGHT / 2 + 16) * dpr);
            let mass = pixels.stroke_mass(x, y, 6 * dpr as i32) / f64::from(dpr);
            phase_masses[(dpr - 1) as usize].push(mass);
        }
        let masses = &phase_masses[(dpr - 1) as usize];
        let mean = masses.iter().sum::<f64>() / masses.len() as f64;
        let range = masses.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - masses.iter().copied().fold(f64::INFINITY, f64::min);
        let variation = range / mean;
        report(&format!(
            "dpr={dpr} phase_masses={masses:?} mean={mean:.6} relative_range={variation:.6}"
        ));
        quality(
            mean > 0.15,
            &format!("DPR {dpr} minor line lost visible energy: {mean:.6}"),
            &mut failures,
        );
        quality(
            variation < 0.05,
            &format!(
                "DPR {dpr} subpixel stroke energy varies by {:.2}%",
                variation * 100.
            ),
            &mut failures,
        );
    }
    let mean1 = phase_masses[0].iter().sum::<f64>() / 8.;
    let mean2 = phase_masses[1].iter().sum::<f64>() / 8.;
    let dpr_drift = (mean2 - mean1).abs() / mean1;
    report(&format!("dpr_logical_stroke_drift={dpr_drift:.6}"));
    quality(
        dpr_drift < 0.10,
        &format!(
            "logical stroke width/opacity changes with DPR by {:.2}%",
            dpr_drift * 100.
        ),
        &mut failures,
    );

    // Rotated box footprints must preserve energy too. Only one x=10 line enters
    // the measured band; z=20/30 crossings and the real axes remain outside it.
    // Each row integrates the complete stroke, then cos(angle) removes the extra
    // length introduced by its tilt. End caps never enter the fixed 192-row band.
    for degrees in [30_f64, 45.] {
        let angle = degrees.to_radians();
        let mut masses = Vec::new();
        for phase in 0..8 {
            let origin_x = 9.25 + phase as f64 / 8. * units_per_logical_pixel;
            let camera = rotated_orthographic(angle, [origin_x, 0., 25.]);
            let pixels = harness
                .render(
                    camera,
                    StaticEnvironment {
                        spacing: 10.,
                        ..settings
                    },
                    1,
                )
                .await;
            if phase == 0 || phase == 4 {
                pixels.capture(&format!("rotated-{degrees}-phase{phase}"));
            }
            let mut sum = 0.;
            for y in 96..288 {
                let x = f64::from(WIDTH) * 0.5 - 0.5
                    + (10. - origin_x) / units_per_logical_pixel / angle.cos()
                    - angle.tan() * (f64::from(y) + 0.5 - f64::from(HEIGHT) * 0.5);
                sum += pixels.stroke_mass(x, f64::from(y), 6);
            }
            masses.push(sum * angle.cos() / 192.);
        }
        let mean = masses.iter().sum::<f64>() / masses.len() as f64;
        let range = masses.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - masses.iter().copied().fold(f64::INFINITY, f64::min);
        let variation = range / mean;
        report(&format!(
            "rotated={degrees} phase_masses={masses:?} mean={mean:.6} relative_range={variation:.6}"
        ));
        quality(
            mean > 0.15,
            &format!("{degrees} degree line lost visible energy: {mean:.6}"),
            &mut failures,
        );
        quality(
            variation < 0.05,
            &format!(
                "{degrees} degree subpixel stroke energy varies by {:.2}%",
                variation * 100.
            ),
            &mut failures,
        );
    }

    // E: a receding X=1 line remains screen-resolvable while Z cells become dense.
    // Subtract a nearby off-line sample to remove horizontal-grid contribution.
    let camera = perspective([0., 0.75, 8.]);
    let pixels = harness.render(camera, settings, 1).await;
    pixels.capture("grazing-alpha");
    let mut signals = Vec::new();
    for z in [-13., -17., -23., -27.] {
        let line = projected(camera, [1., 0., z]);
        let gap = projected(camera, [1.5, 0., z]);
        let signal =
            pixels.stroke_mass(line[0], line[1], 2) - pixels.stroke_mass(gap[0], gap[1], 2);
        signals.push(signal);
        quality(
            signal > 0.10,
            &format!("grazing resolvable line disappears at z={z}: contrast mass={signal:.6}"),
            &mut failures,
        );
    }
    report(&format!("grazing_resolvable_stroke_contrast={signals:?}"));
    // Actual perspective far-field horizontal lines must also survive. Average
    // across both sides of the view to suppress vertical-line phase, omit the
    // colored z axis, and subtract the surrounding local background slope.
    let far_camera = perspective([0., 3., 8.]);
    let far_perspective = harness.render(far_camera, settings, 1).await;
    far_perspective.capture("perspective-far-secondary-alpha");
    let y = projected(far_camera, [0., 0., -100.])[1].round() as i32;
    let row_mean = |row: i32| {
        (80..200)
            .chain(312..432)
            .map(|x| far_perspective.alpha(x, row))
            .sum::<f64>()
            / 240.
    };
    let horizontal_mass = (-2..=2).map(|dy| row_mean(y + dy)).sum::<f64>()
        - 2.5 * (row_mean(y - 4) + row_mean(y + 4));
    report(&format!(
        "perspective_far_secondary_horizontal_mass={horizontal_mass:.6} sample_row={y}"
    ));
    quality(
        horizontal_mass > 0.08,
        &format!(
            "perspective far secondary horizontal line disappears: contrast mass={horizontal_mass:.6}"
        ),
        &mut failures,
    );
    let far_gallery = harness
        .render(
            far_camera,
            StaticEnvironment {
                sky: true,
                ..settings
            },
            1,
        )
        .await;
    far_gallery.capture("perspective-far-secondary");

    for (name, start, end) in [("horizon", 140, 168), ("far", 168, 216), ("near", 260, 340)] {
        let mut sum = 0.;
        let mut square_sum = 0.;
        let mut variation = 0.;
        let count = f64::from((end - start) * (WIDTH as i32 - 32));
        for y in start..end {
            for x in 16..WIDTH as i32 - 16 {
                let a = pixels.alpha(x, y);
                sum += a;
                square_sum += a * a;
                variation += (a - pixels.alpha(x - 1, y)).abs();
            }
        }
        let mean = sum / count;
        let deviation = (square_sum / count - mean * mean).max(0.).sqrt();
        report(&format!(
            "{name}_band alpha_mean={mean:.6} alpha_stddev={deviation:.6} horizontal_total_variation={:.6}",
            variation / count
        ));
    }

    // F: periodic grid phase survives large f64 origins; real axes do not repeat.
    let mut origin_images = Vec::new();
    for (name, origin) in [
        ("origin-near", [0.25, 0., 0.5]),
        ("origin-periodic", [10000.25, 0., -9999.5]),
        ("origin-large", [1e12 + 0.25, 0., -1e12 + 0.5]),
    ] {
        let pixels = harness.render(orthographic(3., origin), settings, 1).await;
        pixels.capture(name);
        origin_images.push(pixels);
    }
    let large_delta = origin_images[1].max_byte_difference(&origin_images[2]);
    let axis_delta = origin_images[0].max_byte_difference(&origin_images[1]);
    report(&format!(
        "large_origin_max_byte_delta={large_delta} real_axis_max_byte_delta={axis_delta}"
    ));
    quality(
        large_delta <= 2,
        &format!("large origin loses local grid phase: max byte delta {large_delta}"),
        &mut failures,
    );
    quality(
        axis_delta > 20,
        "coordinate axes repeat with the periodic grid",
        &mut failures,
    );

    // Exercise actual fine, metre and coarse GPU levels at large origins. The
    // paired origins differ by whole periods of every active A/B pitch (t=0),
    // so both camera-relative pictures must agree without reflecting either one.
    // In particular, fmod(huge_origin, approximate_f64_0.01) loses this phase.
    for spacing in [0.01, 1., 1000.] {
        for (direction, sign) in [("positive", 1.), ("negative", -1.)] {
            let mut phase_pair = Vec::new();
            let mut visible_counts = Vec::new();
            for (distance, integral) in [("near", 1e8), ("far", 1e12)] {
                let origin = [sign * (integral + 0.25), 0., sign * (-integral + 0.5)];
                let pixels = harness
                    .render(
                        orthographic((3. * spacing) as f32, origin),
                        StaticEnvironment {
                            spacing,
                            ..settings
                        },
                        1,
                    )
                    .await;
                pixels.capture(&format!("phase-spacing-{spacing}-{direction}-{distance}"));
                visible_counts.push(
                    pixels
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| p[3] > 8)
                        .count(),
                );
                phase_pair.push(pixels);
            }
            let delta = phase_pair[0].max_byte_difference(&phase_pair[1]);
            report(&format!(
                "large_origin_spacing={spacing} direction={direction} max_byte_delta={delta} visible_pixels={visible_counts:?}"
            ));
            quality(
                visible_counts.iter().all(|count| *count > 200),
                &format!("{spacing} m {direction} origin fixture has no visible grid"),
                &mut failures,
            );
            quality(
                delta <= 2,
                &format!(
                    "{spacing} m {direction} large origin loses phase: max byte delta {delta}"
                ),
                &mut failures,
            );
        }
    }

    assert!(scope.pop().await.is_none(), "GPU validation failed");
    if baseline() {
        report(&format!(
            "baseline captured {} unmet quality checks",
            failures.len()
        ));
    } else {
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn editor_grid_filtering_quality_native() {
    pollster::block_on(editor_grid_filtering_quality());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn editor_palette_rebinds_sky_grid_and_axes_without_changing_camera() {
    pollster::block_on(async {
        let ctx = context().await;
        let mut harness = Harness::new(&ctx);
        let camera = perspective([4., 2., 4.]);
        let sky = StaticEnvironment {
            sky: true,
            ..environment()
        };
        let legacy = harness.render(camera, sky, 1).await;
        for (name, palette) in [
            ("light", ViewportPalette::light()),
            ("dark", ViewportPalette::dark()),
        ] {
            harness.view.set_viewport_palette(Some(palette));
            let mut previous = None;
            for exposure in [1., 4.] {
                harness.view.set_shading(ShadingSettings {
                    mode: ShadingMode::Scene,
                    exposure,
                    tone_mapping: true,
                });
                let pixels = harness.render(camera, sky, 2).await;
                if let Some(reference) = previous {
                    assert!(pixels.max_byte_difference(&reference) <= 1);
                } else {
                    pixels.capture(&format!("scene-{name}"));
                }
                previous = Some(pixels);
            }
            // Align axes with pixel centers. In the top view X runs horizontally,
            // Z vertically, and non-axis lines must be quieter than either axis.
            let top = orthographic(3., [0.5 / 64., 1., 0.5 / 64.]);
            let mapped = harness.render(top, sky, 1).await;
            harness.view.set_shading(ShadingSettings::default());
            let pixels = harness.render(camera, sky, 2).await;
            pixels.capture(&format!("prefab-{name}"));

            let pixels = harness.render(top, sky, 1).await;
            pixels.capture(&format!("top-{name}"));
            let at = |x: usize, y: usize| {
                let i = (y * WIDTH as usize + x) * 4;
                &pixels.rgba[i..i + 3]
            };
            let red = at(100, 192);
            let blue = at(255, 100);
            assert!(red[0] > red[1] && red[0] > red[2], "{red:?}");
            assert!(blue[2] > blue[0] && blue[2] > blue[1], "{blue:?}");
            let bg = at(100, 100);
            for (actual, expected) in bg.iter().zip(palette.ground.to_rgba()) {
                assert!(actual.abs_diff(expected) <= 2, "{bg:?}");
            }
            // Regression: the fitted curve used to wash out thin lines on the light ground.
            let contrast = |image: &Pixels| {
                let green = |y: usize| image.rgba[(y * WIDTH as usize + 100) * 4 + 1];
                green(128).abs_diff(green(100))
            };
            let (flat, fitted) = (contrast(&pixels), contrast(&mapped));
            assert!(
                flat >= 5 && fitted >= 5 && flat.abs_diff(fitted) <= 5,
                "{name} grid contrast: flat={flat}, fitted={fitted}"
            );
            assert!(flat < red[1].abs_diff(bg[1]) && flat < blue[1].abs_diff(bg[1]));
        }
        harness.view.set_viewport_palette(None);
        assert_eq!(harness.render(camera, sky, 1).await.rgba, legacy.rgba);
    });
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn editor_studio_floor_grid_axes_and_shadows_are_independent() {
    use cell_3d::{
        asset::*,
        parametric::{CubeMesh, PARAMETRIC_GENERATOR_VERSION, ParametricMesh, generate_mesh},
        projection::*,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use math::core::Affine3d;

    struct CubeSource(GeneratedGeometryKey, Arc<VerifiedPrimitive>);
    impl SceneRenderSource for CubeSource {
        fn generated_primitive(
            &self,
            key: &GeneratedGeometryKey,
        ) -> Option<Arc<VerifiedPrimitive>> {
            (key == &self.0).then(|| self.1.clone())
        }
        fn resolve(&self, _: &AssetRef) -> Option<ResourceVersion> {
            None
        }
        fn model(&self, _: ResourceVersion) -> Option<&ModelAsset> {
            None
        }
        fn material(&self, _: ResourceVersion) -> Option<&MaterialAsset> {
            None
        }
        fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
            None
        }
        fn block(&self, _: &DataBlock) -> Option<&[u8]> {
            None
        }
    }

    pollster::block_on(async {
        let ctx = context().await;
        let scope = ctx.device().push_error_scope(wgpu::ErrorFilter::Validation);
        let mut harness = Harness::new(&ctx);
        let mesh = generate_mesh(&ParametricMesh::Cube(CubeMesh {
            length: 1.5,
            width: 1.5,
            height: 1.5,
            ..Default::default()
        }))
        .unwrap();
        let key = GeneratedGeometryKey {
            fingerprint: mesh.fingerprint(),
            generator_version: PARAMETRIC_GENERATOR_VERSION,
        };
        let source = CubeSource(
            key.clone(),
            Arc::new(VerifiedPrimitive::from_generated(&mesh).unwrap()),
        );
        let mut ids = SequenceIdGenerator::new(800_000);
        let projection = SceneProjection {
            draws: vec![StaticDraw {
                id: DrawIdentity {
                    component: ProjectedComponentId::Author(ids.generate()),
                    node: LocalId::new("cube").unwrap(),
                    primitive: LocalId::new("primitive").unwrap(),
                },
                entity: ProjectedEntityId::Author(ids.generate()),
                geometry: GeometrySourceKey::Generated(key),
                world: Affine3d::from_scale_rotation_translation(
                    [1.; 3],
                    [0., 0., 0., 1.],
                    [0., 0.75, 0.],
                ),
                material: None,
                cast_shadows: true,
                receive_shadows: true,
                skin_palette: None,
                section_plane: None,
            }],
            unique_primitives: 1,
            bounds: Some(WorldBounds {
                min: [-0.75, 0., -0.75],
                max: [0.75, 1.5, 0.75],
            }),
            ..Default::default()
        };
        harness.renderer.update(&projection, &source).unwrap();
        harness.view.set_shading(ShadingSettings {
            mode: ShadingMode::MaterialPreview,
            ..Default::default()
        });
        let camera = perspective([-4., 2.8, 5.]);
        let settings = StaticEnvironment {
            studio: true,
            sky: false,
            ..StaticEnvironment::editor(Vec2::new(WIDTH as f32, HEIGHT as f32), 7.)
        };

        let mut failures = Vec::new();
        for (theme, palette) in [
            ("light", ViewportPalette::light()),
            ("dark", ViewportPalette::dark()),
        ] {
            harness.view.set_viewport_palette(Some(palette));
            harness.clear = ViewportPalette::linear(palette.background).map(f64::from);
            let mut variants = Vec::new();
            for (name, plane_fill, grid, axes, studio_shadows) in [
                ("background", false, false, false, false),
                ("grid", false, true, false, false),
                ("ground", true, false, false, false),
                ("ground-grid", true, true, false, false),
                ("axes", false, false, true, false),
                ("grid-axes", false, true, true, false),
                ("ground-shadow", true, false, false, true),
                ("all", true, true, true, true),
            ] {
                let pixels = harness
                    .render(
                        camera,
                        StaticEnvironment {
                            plane_fill,
                            grid,
                            axes: Some(axes),
                            studio_shadows,
                            ..settings
                        },
                        1,
                    )
                    .await;
                assert_eq!(harness.view.stats().instances, 1);
                pixels.capture(&format!("studio-{theme}-{name}"));
                variants.push(pixels);
            }

            let changed = |a: &Pixels, b: &Pixels| {
                a.rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(b.rgba.as_chunks::<4>().0)
                    .filter(|(a, b)| a[..3].iter().zip(&b[..3]).any(|(a, b)| a.abs_diff(*b) > 4))
                    .count()
            };
            for (a, b, toggle, minimum) in [
                (0, 1, "grid without ground", 100),
                (2, 3, "grid with ground", 100),
                (0, 2, "ground without grid", 1000),
                (1, 3, "ground with grid", 1000),
                (0, 4, "axes without grid", 100),
                (1, 5, "axes with grid", 100),
                (4, 5, "grid with axes", 100),
            ] {
                let count = changed(&variants[a], &variants[b]);
                report(&format!("studio {theme} {toggle}: {count} changed pixels"));
                quality(
                    count > minimum,
                    &format!("studio {theme} {toggle}: {count} changed pixels"),
                    &mut failures,
                );
            }

            let darkened = variants[2]
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .zip(variants[6].rgba.as_chunks::<4>().0)
                .filter(|(lit, shaded)| lit[1] > shaded[1].saturating_add(4))
                .count();
            report(&format!(
                "studio {theme} ground shadow: {darkened} darkened pixels"
            ));
            quality(
                darkened > 50,
                &format!("studio {theme}: {darkened} shadow pixels"),
                &mut failures,
            );
        }
        assert!(scope.pop().await.is_none(), "GPU validation failed");
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}
