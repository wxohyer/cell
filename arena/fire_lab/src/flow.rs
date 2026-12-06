//! 半分辨率速度网格和固定迭代预算的压力投影。

const SIZE: [u32; 3] = [32, 48, 32];
const PRESSURE_ITERATIONS: usize = 12;

struct Pass<const N: usize> {
    pipeline: wgpu::ComputePipeline,
    groups: [wgpu::BindGroup; N],
}

impl<const N: usize> Pass<N> {
    fn new<'a>(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        name: &'static str,
        bindings: impl Fn(usize) -> Vec<wgpu::BindGroupEntry<'a>>,
    ) -> Self {
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(name),
            layout: None,
            module: shader,
            entry_point: Some(name),
            compilation_options: Default::default(),
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        let groups = std::array::from_fn(|index| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(name),
                layout: &layout,
                entries: &bindings(index),
            })
        });
        Self { pipeline, groups }
    }

    fn encode(&self, pass: &mut wgpu::ComputePass<'_>, index: usize) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.groups[index], &[]);
        let [x, y, z] = SIZE.map(|count| count.div_ceil(4));
        pass.dispatch_workgroups(x, y, z);
    }
}

pub struct Flow {
    pub velocity: [wgpu::TextureView; 2],
    advect: Pass<2>,
    divergence: Pass<1>,
    jacobi: Pass<2>,
    project: Pass<2>,
}

impl Flow {
    pub fn new(
        device: &wgpu::Device,
        uniform: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        fields: &[wgpu::TextureView; 2],
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("campfire velocity and pressure"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(include_str!("field.wgsl"), include_str!("flow.wgsl")).into(),
            ),
        });
        let texture = |label, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: SIZE[0],
                        height: SIZE[1],
                        depth_or_array_layers: SIZE[2],
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D3,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::STORAGE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let velocity =
            std::array::from_fn(|_| texture("campfire velocity", wgpu::TextureFormat::Rgba16Float));
        let tentative = texture(
            "campfire transported velocity",
            wgpu::TextureFormat::Rgba16Float,
        );
        let divergence = texture(
            "campfire velocity divergence",
            wgpu::TextureFormat::R32Float,
        );
        let pressure = [
            texture("campfire pressure A", wgpu::TextureFormat::R32Float),
            texture("campfire pressure B", wgpu::TextureFormat::R32Float),
        ];
        let parameters = wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        };
        let linear = wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::Sampler(sampler),
        };
        let advect = Pass::new(device, &shader, "move_velocity", |index| {
            vec![
                parameters.clone(),
                view(1, &fields[index]),
                linear.clone(),
                view(3, &velocity[index]),
                view(7, &tentative),
            ]
        });
        let measure = Pass::new(device, &shader, "measure_divergence", |_| {
            vec![
                view(4, &tentative),
                view(8, &divergence),
                view(9, &pressure[0]),
            ]
        });
        let jacobi = Pass::new(device, &shader, "relax_pressure", |index| {
            vec![
                view(5, &divergence),
                view(6, &pressure[index]),
                view(9, &pressure[1 - index]),
            ]
        });
        let project = Pass::new(device, &shader, "project_velocity", |index| {
            vec![
                parameters.clone(),
                view(4, &tentative),
                view(6, &pressure[PRESSURE_ITERATIONS % 2]),
                view(7, &velocity[1 - index]),
            ]
        });
        Self {
            velocity,
            advect,
            divergence: measure,
            jacobi,
            project,
        }
    }

    pub fn encode(&self, pass: &mut wgpu::ComputePass<'_>, current: usize, reset: bool) {
        if !reset {
            self.advect.encode(pass, current);
            self.divergence.encode(pass, 0);
            for iteration in 0..PRESSURE_ITERATIONS {
                self.jacobi.encode(pass, iteration % 2);
            }
        }
        self.project.encode(pass, current);
    }
}

fn view(binding: u32, texture: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(texture),
    }
}
