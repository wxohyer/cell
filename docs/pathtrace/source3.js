Object.assign(lessons, {
  "21": {
    "blocks": [
      {
        "rev": "348dd0c6d",
        "path": "render/src/pathtrace/shaders/bsdf.wgsl",
        "line": 60,
        "code": "fn valid_shading_normal(ns: vec3<f32>, ng: vec3<f32>, wo: vec3<f32>) -> vec3<f32> {\n    let z = dot(wo, ng);\n    let cos_n = dot(ns, ng);\n    let limit = min(0.9 * z, 0.01);\n    if cos_n > 0.0 && 2.0 * dot(wo, ns) * cos_n - z >= limit {\n        return ns;\n    }\n\n    // Rotate towards ng in the original tilt plane. Projecting the reflected\n    // ray onto the surface instead can rotate the azimuth of a normal-map detail.\n    let tilt = ns - ng * cos_n;\n    if z <= 1e-6 || dot(tilt, tilt) <= 1e-12 {\n        return ng;\n    }\n    let axis = normalize(tilt);\n    let x = dot(wo, axis);\n    // The reflected ray's height is z*cos(2θ) + x*sin(2θ). Solve for\n    // tan(θ) at the limit, rationalizing the positive root when x < 0.\n    let root = sqrt(x * x + (z - limit) * (z + limit));\n    let sin_cos = select(vec2<f32>(z - limit, root - x), vec2<f32>(root + x, z + limit), x >= 0.0);\n    return normalize(axis * sin_cos.x + ng * sin_cos.y);\n}",
        "notes": [
          [
            2,
            "wo 从命中点指向观察者。与几何法线 ng 点乘得到视线向上的分量 z。贴着表面看时，z 接近零。"
          ],
          [
            4,
            "正常情况下给反射留 0.01 的高度。若视线本身比这更低，改用 0.9z，保证转回几何法线就能满足要求。"
          ],
          [
            5,
            "先检查着色法线 ns 朝外，再算镜面反射向上的分量。达到下限就原样返回，避免把健康的凹凸磨平。"
          ],
          [
            11,
            "去掉 ns 沿 ng 的分量，余下的 tilt 记录纹路往哪边倾斜。视线太平或倾斜量太小时，直接用 ng 避免数值不稳。"
          ],
          [
            19,
            "root 来自一个二次方程。下一行把同一个正根写成两种等价的比值，按 x 的正负选择，避免两个接近的数相减。"
          ],
          [
            21,
            "把原来的倾斜方向和竖直方向按新比例相加，再把长度调回 1。这样只改坡度，保留纹路的朝向。"
          ]
        ]
      },
      {
        "rev": "348dd0c6d",
        "path": "render/src/pathtrace/shaders/bsdf.wgsl",
        "line": 237,
        "code": "    var final_n = shading_n;\n    if slots_0_3.z >= 0 && m2.w > 0.0 {\n        let nmap = sample_atlas_info(slots_0_3.z, uv01, uv23).rgb;\n        final_n = mapped_normal(nmap, m2.w, world_t, world_b, shading_n);\n    }\n    final_n = valid_shading_normal(final_n, hit.geom_normal, world_wo);\n    surf.normal = final_n;",
        "notes": [
          [
            1,
            "即使材质没有法线贴图，插值后的平滑法线也可能偏离三角形法线。"
          ],
          [
            4,
            "有有效贴图和正的强度时，先算贴图扰动后的世界空间法线。"
          ],
          [
            6,
            "校正放在条件块外，两条路径都会经过它。清漆层用自己的法线再做一次同样的检查。"
          ]
        ]
      }
    ],
    "math": "令 v = wo、n = ns、g = ng，三者都是单位向量。镜面反射 r = 2(v·n)n − v，向上分量 h = r·g = 2(v·n)(n·g) − z。比如 z = 0.10、v·n = 0.04、n·g ≈ 0.998，h ≈ −0.020，低于要求的 0.01。令 θ 是 n 相对 g 的倾角，x 是 v 沿倾斜方向的分量。把 h = z cos(2θ) + x sin(2θ) 设为下限 L，代入 t = tan θ，可得 (z + L)t² − 2xt − (z − L) = 0。代码用正根还原法线。",
    "why": "纸上画的反射线一旦越过水平线，h 就变为负数。旧版只在读取法线贴图后修正反射，漏掉了车身的平滑表面。把检查移出分支，才覆盖了复算发现的 220 个点。53,042 个像素中心复算通过，仍需另测像素内部的随机落点和后续反弹。"
  },
  "22": {
    "blocks": [
      {
        "rev": "9c7b2cd83",
        "path": "render/src/pathtrace/light_tree.rs",
        "line": 496,
        "code": "        // Use actual R32F CDF intervals for both NEE and BSDF-hit MIS, even\n        // where tiny intervals next to an HDR spike rounded to zero.\n        let area = d_phi * ((y as f64 * d_theta).cos() - ((y + 1) as f64 * d_theta).cos());\n        let row_density = if total > 0.0 {\n            f64::from(cdf[y + 1] - cdf[y]) / area\n        } else {\n            0.0\n        };\n        let offset = h + 1 + y * (w + 1);\n        for x in 0..w {\n            let probability = f64::from(cdf[offset + x + 1] - cdf[offset + x]);\n            rgba[(y * w + x) * 4 + 3] = (row_density * probability) as f32;\n        }",
        "notes": [
          [
            3,
            "d_phi 是每列跨过的经度，d_theta 是每行跨过的极角。上、下边界的余弦差决定这一行在单位球上占多高。"
          ],
          [
            5,
            "相邻累计概率相减得出抽中整行的实际概率。直接读单精度表，能让计算和 GPU 真正抽到的区间一致。"
          ],
          [
            11,
            "选定行后，再用该行自己的累计表求抽中第 x 列的条件概率。两次抽样的概率要相乘。"
          ],
          [
            12,
            "第 4 个通道存单位立体角上的概率密度。主动找光和反射碰到天空时，都能从同一张表读取它。"
          ]
        ]
      },
      {
        "rev": "9c7b2cd83",
        "path": "render/src/pathtrace/shaders/lights.wgsl",
        "line": 101,
        "code": "fn environment_row_v(row: u32, height: u32, fraction: f32) -> f32 {\n    let south = row * 2u >= height;\n    let i = select(row, height - 1u - row, south);\n    let bounds = sin(vec2<f32>(f32(i), f32(i + 1u)) * (0.5 * PI / f32(height)));\n    let t = select(fraction, 1.0 - fraction, south);\n    let cap = mix(bounds.x * bounds.x, bounds.y * bounds.y, t);\n    let v = 2.0 * INV_PI * asin(sqrt(clamp(cap, 0.0, 1.0)));\n    return select(v, 1.0 - v, south);\n}",
        "notes": [
          [
            2,
            "南半球把行号倒过来，始终以较近的极点为起点。靠极点时直接相减两个接近 1 的余弦值容易丢失精度。"
          ],
          [
            6,
            "在两个边界的 sin²(θ/2) 之间插值。因为它等于 (1 − cos θ)/2，这相当于把球面面积均分。"
          ],
          [
            7,
            "先开平方，再用反正弦还原半角。换成全景图的纵坐标 v 后，还要把南半球的方向翻回去。"
          ]
        ]
      }
    ],
    "math": "经纬图有 W 列、H 行。第 y 行上下边界为 θ₀ = πy/H、θ₁ = π(y + 1)/H。一格立体角 Ω = (2π/W)(cos θ₀ − cos θ₁)。4 × 4 的纯白天空里，第一行每格约占 0.460 球面度，第二行每格约占 1.111 球面度。后者被抽中的机会约为前者的 2.41 倍。整球面积相加得 4π，每格的方向密度都是 (Ω/4π)/Ω = 1/(4π)。",
    "why": "地球仪上相同经纬跨度的两格，越靠近极点，代表的方向越少。亮度相同时按面积分配机会，亮点则按所在区域的亮度积分增加机会。为保留小亮点跨格和跨接缝的贡献，CPU 制表从 20.2 增到 27.1 毫秒。这 6.9 毫秒发生在准备环境时，不会随每条射线重复。"
  },
  "23": {
    "blocks": [
      {
        "rev": "cca7b6590",
        "path": "render/src/pathtrace/shaders/bvh.wgsl",
        "line": 263,
        "code": "            let d0 = intersect_aabb(origin, world_inv, n0.aabb_min, n0.aabb_max, t_min, best.t);\n            let d1 = intersect_aabb(origin, world_inv, n1.aabb_min, n1.aabb_max, t_min, best.t);\n            // Descend immediately. Only a second, intersected child needs a stack slot.\n            // Visit the right child first on ties to preserve stochastic alpha order.\n            if d0 >= 0.0 || d1 >= 0.0 {\n                let left_first = d1 < 0.0 || (d0 >= 0.0 && d0 < d1);\n                if d0 >= 0.0 && d1 >= 0.0 {\n                    tlas_stack[tlas_sp] = select(c0, c1, left_first);\n                    tlas_sp += 1u;\n                }\n                tlas_idx = select(c1, c0, left_first);\n                continue;\n            }\n        }\n        if tlas_sp == 0u { break; }\n        tlas_sp -= 1u;\n        tlas_idx = tlas_stack[tlas_sp];",
        "notes": [
          [
            1,
            "d0、d1 是射线进入两个子盒的距离参数，负数表示查找区间内未命中。best.t 把区间限制在当前最近交点以内。"
          ],
          [
            6,
            "右盒未中，或左盒确实更近，就先走左边。距离相等时严格小于不成立，沿用先右后左的顺序。"
          ],
          [
            8,
            "WGSL 的 select 在条件为真时选第二项。若先走左边，栈里就存右边 c1。只有两个盒子都命中才写栈。"
          ],
          [
            11,
            "交换 select 的两个候选值，取出现在要走的分支，直接进入下一轮循环。"
          ],
          [
            15,
            "走到叶子或两个子盒都没中，就取回最近一次暂存的岔路。栈空时才结束这一层级的搜索。"
          ]
        ]
      },
      {
        "rev": "cca7b6590",
        "path": "render/src/pathtrace/bvh.rs",
        "line": 119,
        "code": "        // The WGSL traversal can defer one sibling per level. At the stack\n        // limit keep the remaining primitives in one leaf instead of losing hits.\n        if count <= max_leaf || task.depth == 32 {\n            nodes[task.node_idx] = GpuBvhNode {\n                aabb_min: bounds.min,\n                left_first: task.start as u32,\n                aabb_max: bounds.max,\n                count: count as u32,\n            };\n            continue;\n        }",
        "notes": [
          [
            3,
            "CPU 建树时同时检查叶子大小和深度。深度到 32，即使剩余图元很多，也在这里停止分裂。"
          ],
          [
            6,
            "叶子里的 left_first 指向重排后的图元区间起点，此时它的含义和内部节点不同。"
          ],
          [
            8,
            "把剩余数量全部写入叶子。代价是可能需要多查几个图元，收益是 GPU 可以用固定长度的栈遍历完整棵树。"
          ]
        ]
      }
    ],
    "math": "设沿途有 S 个节点只命中一个子盒，D 个节点同时命中两个。只数这些节点向栈中写入的子节点编号，旧法写 S + 2D 次，新法写 D 次。例如 S = 6、D = 3，写入从 12 次减到 3 次。沿一条下降路径，每层最多留下一个待查分支，深度 32 对应最多 32 个槽位。",
    "why": "近盒可能只有空隙，不能据此丢掉远盒。保留原来的平局顺序，还能让半透明测试按相同次序消耗随机数。看机械臂细缝，连噪点位置都能对上，原始 HDR 也逐字节相同。采样中位耗时降约 11.3% 是与下一章一起测得的，不能把全部降幅归给少写栈。"
  },
  "24": {
    "blocks": [
      {
        "rev": "8394a68a5",
        "path": "render/src/pathtrace/shaders/tally.wgsl",
        "line": 53,
        "code": "    let spp = textureLoad(util_sample_count, ipixel).r & SAMPLE_COUNT_MASK;\n\n    let has_guides = (util_params.dims.w & 1u) != 0u;\n    let has_catcher = (util_params.dims.w & 2u) != 0u;\n\n    let n = util_params.chunk.y;\n    pack_rgb(4u * gid.x, max(vec3<f32>(r, g, b), vec3<f32>(0.0)));\n    snapshot_out[4u * gid.x + 3u] = bitcast<u32>(a);\n    snapshot_out[4u * n + gid.x] = spp;",
        "notes": [
          [
            1,
            "计数纹理还存着辅助标记。用掩码只留下实际样本数，CPU 收到的才是可用的 SPP。"
          ],
          [
            3,
            "两个标志分别决定是否需要降噪引导图和接影数据，普通快照不用为每一种情况留空位。"
          ],
          [
            6,
            "n 是本次传输的实际像素数。最后一块较短时，各图层的起点也跟着前移。"
          ],
          [
            8,
            "每个像素先占连续四个 32 位字，前三个存 RGB，最后一个按原始位模式存覆盖率。"
          ],
          [
            9,
            "整块 RGBA 共占 4n 个字。接下来的 n 个字存样本数，随后才轮到可选图层。"
          ]
        ]
      },
      {
        "rev": "8394a68a5",
        "path": "render/src/pathtrace/tracer/readback.rs",
        "line": 93,
        "code": "    fn append_planes(&mut self, mapped: &[u8], count: usize) {\n        // The pack kernel already clamps coverage and all guides. The mapped\n        // range starts at zero and all planes are aligned to a 32-bit word.\n        let (rgba, rest) = mapped.split_at(count * size_of::<[f32; 4]>());\n        let (samples, mut rest) = rest.split_at(count * size_of::<u32>());\n        self.pixels.extend_from_slice(bytemuck::cast_slice(rgba));\n        self.samples\n            .extend_from_slice(bytemuck::cast_slice(samples));\n        for target in [\n            &mut self.albedo,\n            &mut self.normals,\n            &mut self.shadow_catcher,\n        ]\n        .into_iter()\n        .flatten()\n        {\n            let (data, tail) = rest.split_at(count * size_of::<[f32; 3]>());\n            target.extend_from_slice(bytemuck::cast_slice(data));\n            rest = tail;\n        }\n        debug_assert!(rest.is_empty());\n    }",
        "notes": [
          [
            4,
            "CPU 按相同顺序切字节。前 16 × count 字节是颜色和覆盖率，接着 4 × count 字节是样本数。"
          ],
          [
            9,
            "可选层的先后次序必须与 GPU 打包一致。反照率、法线、接影各有三个浮点分量。"
          ],
          [
            15,
            "flatten 跳过未启用的目标图层，因而不会从字节流里误读一张空图。"
          ],
          [
            17,
            "每启用一层就再切下 12 × count 字节，追加进对应数组。调试时还会检查末尾没有剩余字节。"
          ]
        ]
      }
    ],
    "math": "一个 32 位字占 4 字节。基础层需要 (4 + 1) × 4 = 20 字节，加入两张 RGB 引导图为 (5 + 3 + 3) × 4 = 44 字节，再带接影层为 56 字节。按每块 8 MiB 计算，常规快照最多装下 ⌊8,388,608 / 44⌋ = 190,650 个像素。960 × 600 的图传完三整块，最后一块只剩 4,050 个像素。",
    "why": "如果最后一块仍按整块大小定位，CPU 就会在错误位置读取法线，地面的细阴影也可能受影响。新布局省去空层和对齐填充，回读中位耗时少了 1.61 毫秒。上传直接写入暂存区，又少了 1.04 毫秒。线性 OIDN 输出逐字节相同，但这两项差值无法说明 CPU 过滤也变快了。"
  },
  "25": {
    "blocks": [
      {
        "rev": "cc78bf96f",
        "path": "frontend/asset_preview/src/trace_recipe_preview.rs",
        "line": 128,
        "code": "        let display = (physical(w), physical(h));\n        let (x, y) = (f64::from(display.0), f64::from(display.1));\n        let mut factor = f64::from(scale);\n        if let Some(batch) = motion_batch {\n            // Leave room for filtering and UI in a motion frame. At 4K pixels\n            // per batch allow four batches to avoid a postage-stamp preview.\n            let quantum = render::core::gpu_work::GpuWorkPriority::Interactive.pixel_quantum();\n            let pixels = batch.clamp(16_384, quantum / 2);\n            factor = (factor * 0.5).min((f64::from(pixels) / (x * y)).sqrt());\n        }\n        let dim = |v: f64| {\n            if motion_batch.is_some() {\n                (v * factor).floor().max(1.) as u32\n            } else {\n                (v * factor).round().max(1.) as u32\n            }\n        };\n        Some(Self {\n            sample: [dim(x), dim(y)],\n            display,\n        })",
        "notes": [
          [
            1,
            "先记下要显示的物理尺寸。后面只缩小光追实际采样的图，界面仍占满同一个视口。"
          ],
          [
            8,
            "把运动时的像素额度限制在 16,384 至 131,072 之间。最小档每批 4,096 个像素，因此允许用四批凑出预览。"
          ],
          [
            9,
            "factor 同时作用在宽和高上，面积取决于它的平方。把像素额度除以原面积再开方，得到能放下的最大线性比例。"
          ],
          [
            13,
            "运动时向下取整，避免两边四舍五入后一起超过额度。极小尺寸也至少保留一像素。"
          ],
          [
            19,
            "sample 存实际采样尺寸，display 保持原值。面板因此能区分用户选择的比例和当前正在计算的尺寸。"
          ]
        ]
      },
      {
        "rev": "cc78bf96f",
        "path": "frontend/asset_preview/src/model_document_trace.rs",
        "line": 625,
        "code": "        let moving = self.trace.moving_at(Instant::now());\n        let Some(viewport) = ModelViewport::new(\n            bounds.size(),\n            frame.scale_factor,\n            frame.context.device().limits().max_texture_dimension_2d,\n            self.controls.trace_scale(),\n            moving.then(|| self.controls.trace_batch_pixels()),\n        ) else {\n            return true;\n        };\n        // Keep Host feedback active until the settle deadline even if the\n        // reduced job completes early, without waiting for another input event.\n        if moving || self.trace.view.producer.model_sample_size() != Some(viewport.sample) {\n            self.feedback_pending = true;\n        }\n        self.trace.view.producer.set_model_viewport(viewport);",
        "notes": [
          [
            1,
            "按当前时刻判断相机是否仍在运动期。最后一次运动后的 180 毫秒内，沿用低分辨率策略。"
          ],
          [
            7,
            "只有运动期才传入批次大小。静止后传入空值，前一段代码就会直接用用户选择的比例。"
          ],
          [
            13,
            "就算低分辨率那一轮已经完成，也让宿主继续检查截止时间。这样松开鼠标后，无需再动一下才恢复清晰画面。"
          ]
        ]
      }
    ],
    "math": "设显示宽高为 W、H，选择的比例为 s，运动时的像素额度为 P。宽高同乘 f 后，像素数约为 WHf²，故 f = min(s/2, √(P/(WH)))。代入 W = 1648、H = 1062、s = 1、P = 131,072，得到 f ≈ 0.27366。两边分别约为 450.995 和 290.629，向下取整后是 450 × 290，共 130,500 个像素。",
    "why": "若只将宽高减半，仍有 824 × 531 = 437,544 个像素。按每批 262,144 个像素算，需要两批才能看到整个视角。加上面积上限后，一批就能覆盖它。截图右侧是静止时恢复的尺寸，运动尺寸来自日志，无法从这张静帧推算输入延迟。"
  },
  "26": {
    "blocks": [
      {
        "rev": "b2f53bcbf",
        "path": "render/src/pathtrace/tracer/encode_and_resolve.rs",
        "line": 107,
        "code": "        let mode_bits = (settings.background_mode & 7)\n            | ((settings.debug_mode & 7) << 3)\n            | (u32::from(settings.hide_rect_lights_from_camera) << 6)\n            | (u32::from(settings.conservative_roulette) << 7)\n            | (u32::from(adaptive_sweep.is_some()) << 8)\n            | (u32::from(adaptive_sweep == Some(31)) << 10)\n            | (u32::from(adaptive_sweep.is_some_and(|sweep| sweep >= 32 && sweep % 8 != 7)) << 9);",
        "notes": [
          [
            5,
            "第 8 位表示当前任务允许自适应。固定采样任务没有轮次参数，这一位为零。"
          ],
          [
            6,
            "轮次从零开始计数，所以 31 表示第 32 轮。第 10 位只在这一轮通知 GPU 做整组检查。"
          ],
          [
            7,
            "第 9 位表示本轮允许跳过稳定像素。余数为 7 时关闭它，保证第 40、48、56、64 轮仍然会复查。"
          ]
        ]
      },
      {
        "rev": "b2f53bcbf",
        "path": "render/src/pathtrace/shaders/megakernel.wgsl",
        "line": 78,
        "code": "    let adaptive = (params.sampling_flags.z & 256u) != 0u;\n    var was_stable = blend_span == 0u && (state & PEAK_MASK) == (1u << PEAK_SHIFT);\n    // Vote once, immediately before committing the 32nd sample. All lanes\n    // participate, including padding lanes of the last partial workgroup.\n    if (params.sampling_flags.z & 1024u) != 0u {\n        if in_tile && !was_stable {\n            atomicStore(&needs_full_rate, 1u);\n        }\n        workgroupBarrier();\n        was_stable = atomicLoad(&needs_full_rate) == 0u;\n    }\n    if !in_tile || ((params.sampling_flags.z & 512u) != 0u && was_stable && prev_samples >= 32u) {\n        return;\n    }\n    var stable_background = false;\n    rng_init(seed, pixel, prev_samples, sampling_mode);",
        "notes": [
          [
            2,
            "只有从未记录 Blend 变化时，才能把峰值字段中的这个标记解释为稳定背景，避免混用两类信息。"
          ],
          [
            7,
            "任一有效线程发现历史不稳定，就把组内共享标志写成 1。多个线程同时投反对票也得到同一结果。"
          ],
          [
            9,
            "所有线程都要先走到同步点，连末组补齐的空线程也要参加，之后读到的才是全组结论。"
          ],
          [
            12,
            "只有本轮允许跳过、此前稳定、并且已积累至少 32 个真实样本，才提前结束有效像素的工作。"
          ],
          [
            16,
            "初始化随机序列用的是实际样本数。提前返回的线程既没消耗随机序号，也没往平均值里添一个重复样本。"
          ]
        ]
      }
    ],
    "math": "设总轮数为 R ≥ 32。一直稳定的背景像素实际采样 N = 32 + ⌊(R − 32)/8⌋ 次。跑到第 64 轮时它只采 36 次，省下 28 次。轮廓像素仍可采满 64 次。整图实测平均为 51.18 次，节省比例 (64 − 51.18)/64 ≈ 20.0%。",
    "why": "拖过车轮外沿时，整组投票的作用最明显。只要先前有一个位置碰到车轮，周围背景也继续逐轮采样。省掉的大多是立即飞出场景的短路径，所以采样耗时只降约 4.8%。极细几何仍可能逃过前 32 轮，另一次实窗测试有 51 个像素发生变化。"
  },
  "27": {
    "blocks": [
      {
        "rev": "550ccbaa5",
        "path": "render/src/pathtrace/shaders/bsdf.wgsl",
        "line": 47,
        "code": "fn mapped_normal(texel: vec3<f32>, scale: f32, t: vec3<f32>, b: vec3<f32>, n: vec3<f32>) -> vec3<f32> {\n    let local = texel * 2.0 - vec3<f32>(1.0);\n    // glTF scales both tangent axes only. Factor out max(1, scale) before\n    // normalization so even large finite scales cannot overflow the squared length.\n    let xy = local.xy * min(1.0, scale);\n    let z = max(local.z, 0.0) / max(1.0, scale);\n    let v = t * xy.x + b * xy.y + n * z;\n    if dot(v, v) <= 1e-20 {\n        return n;\n    }\n    return normalize(v);\n}",
        "notes": [
          [
            2,
            "贴图通道从 0 到 1，乘 2 再减 1 就得到有正负的方向分量。例如绿色 0.75 代表局部 Y 为 +0.5。"
          ],
          [
            5,
            "Cell 对 X、Y 用同一强度。强度大于 1 时，下一行改为缩小 Z，归一化后的方向等价，也避免把数值乘得太大。"
          ],
          [
            7,
            "t、b、n 分别是切线、副切线和表面法线。Y 的符号只决定沿 b 往哪边倾斜，足以互换凸起两侧的受光。"
          ],
          [
            8,
            "如果合成方向几乎没有长度，就退回原法线。否则除以自身长度，让方向向量长度为 1。"
          ]
        ]
      },
      {
        "rev": "550ccbaa5",
        "path": "render/src/pathtrace/shaders/resolve.wgsl",
        "line": 162,
        "code": "    let span = high - low;\n    let detail = smoothstep(0.025, 0.10, span) * (1.0 - smoothstep(0.10, 0.22, span));\n    let weight = resolve_params.exposure.y * detail;\n    let residual = center - 0.25 * sum;\n    var delta = clamp(residual * weight, max(low - center, -0.055), min(high - center, 0.055));\n    if !realtime {\n        // The host only enables detail on a planar source after final denoising.\n        // A thin line turns back on both sides along one axis. A step has\n        // no turn, and an isolated speck turns equally along both axes.\n        let slopes = (center - neighbors) * sign(residual);\n        let turns = max(min(slopes.xz, slopes.yw), vec2<f32>(0.0));\n        let ridge = max(turns.x, turns.y);\n        let direction = smoothstep(0.012, 0.045, abs(turns.x - turns.y));\n        let support = direction * (1.0 - smoothstep(0.30, 0.60, ridge));",
        "notes": [
          [
            2,
            "旧版锐化先看邻域最大和最小亮度之差。反差太小就少动，反差太大也收手，以免加重硬边。"
          ],
          [
            4,
            "中心亮度减去上下左右的均值，得到亮暗偏差 residual。正数有变亮的趋势，负数有变暗的趋势。"
          ],
          [
            11,
            "把左右、上下分别配对，各取较弱一侧的变化。单边台阶总有一侧接近零，难以被认成细线。"
          ],
          [
            13,
            "比较横竖两组的反差。斜纹和孤点都可能让两组一样强，这解释了旧版为何容易漏掉斜向木纹。"
          ]
        ]
      }
    ],
    "math": "对模型内部 N 个像素，RGB 平均绝对差 MAE = Σ|Cell − Three|/(3N)，求和覆盖每个像素的三个 8 位通道。室内岩石有 84,232 个统计像素，要平均 252,696 个差值。仅 OIDN 时，三种环境的 MAE 从 (7.93 + 10.48 + 9.49)/3 = 9.30 变成 (2.97 + 4.50 + 3.34)/3 ≈ 3.60。",
    "why": "这一阶段只提交实验报告，下方摘录与实测基线 b2f53bcbf 中的 Cell 代码一致。滑块两边都来自 Three 示例，只切换法线 Y 系数。岩石明暗在降噪前就不同，先查法线方向。树皮在锐化后才拉开差距，另查显示处理。MAE 下降说明两端更接近，凸纹方向还要用已知形状检验。"
  },
  "28": {
    "blocks": [
      {
        "rev": "a8f22f359",
        "path": "render/src/pathtrace/prepare.rs",
        "line": 920,
        "code": "        let s1 = w1[0] - w0[0];\n        let t1 = w1[1] - w0[1];\n        let s2 = w2[0] - w0[0];\n        let t2 = w2[1] - w0[1];\n        let denom = s1 * t2 - s2 * t1;\n        if denom.abs() <= 1e-12 {\n            continue;\n        }\n        let r = 1.0 / denom;\n        let sdir = [\n            (t2 * x1 - t1 * x2) * r,\n            (t2 * y1 - t1 * y2) * r,\n            (t2 * z1 - t1 * z2) * r,\n        ];",
        "notes": [
          [
            1,
            "从同一个 UV 顶点 w0 出发，分别走向 w1、w2。s 表示横向 U 的增量，t 表示纵向 V 的增量。"
          ],
          [
            5,
            "denom 是两条 UV 边组成的行列式。绝对值代表平行四边形面积，符号记录两条边的绕向。"
          ],
          [
            6,
            "UV 几乎压成一条线时，无法可靠地区分横向和纵向。跳过这张三角形的贡献，避免除以极小的数。"
          ],
          [
            10,
            "把三维空间的两条边按 UV 增量重新组合，解出沿 U 增加一个单位时的空间位移 sdir。"
          ]
        ]
      },
      {
        "rev": "a8f22f359",
        "path": "render/src/pathtrace/prepare.rs",
        "line": 941,
        "code": "        let sign = if denom < 0. { -1 } else { 1 };\n        for (corner, src) in [i0, i1, i2].into_iter().enumerate() {\n            let mut idx = src;\n            if !g.indices.is_empty() {\n                let (first, copy) = &mut orientation[src];\n                if *first == 0 {\n                    *first = sign;\n                } else if *first != sign {\n                    let split = *copy.get_or_insert_with(|| {\n                        generated.copies.push(src);\n                        tan1.push([0.; 3]);\n                        tan2.push([0.; 3]);\n                        (tan1.len() - 1) as u32\n                    });\n                    generated.indices.get_or_insert_with(|| g.indices.clone())[3 * t + corner] =\n                        split;\n                    idx = split as usize;\n                }\n            }\n            for k in 0..3 {\n                tan1[idx][k] += sdir[k];\n                tan2[idx][k] += tdir[k];\n            }\n        }",
        "notes": [
          [
            1,
            "同一条几何接缝两侧可能有相同位置和 UV 值，仍可通过各自三角形的绕向符号分组。"
          ],
          [
            5,
            "每个源顶点记住第一次见到的符号和可选的副本索引。同向三角形继续使用原索引。"
          ],
          [
            9,
            "第一次遇到反向时才给两组方向和各加一个空位。之后所有反向三角形共用这个副本，避免反复复制。"
          ],
          [
            15,
            "只改渲染准备阶段生成的索引数组，让这个三角形的当前角指向副本。原资产的索引保持不变。"
          ],
          [
            21,
            "最后按分组后的索引累加 U 和 V 两个方向。同一位置的镜像两侧从此各有一组和，方向不会互相抵消。"
          ]
        ]
      }
    ],
    "math": "两条空间边为 E₁、E₂，对应 UV 增量 (s₁,t₁)、(s₂,t₂)。从 Eᵢ = sᵢT + tᵢB 消去副切线 B，得到切线 T = (t₂E₁ − t₁E₂)/(s₁t₂ − s₂t₁)。若 UV 边是 (1,0)、(0,1)，则 T = E₁。沿 U 镜像后第一条边变成 (−1,0)，此时 T = −E₁。两者相加恰好为零，无法再确定纹路方向。",
    "why": "六格测试把中间一列镜像，几何外形没有变化，正好能检查分组是否消除了错误的斜向明暗。和六格各用独立顶点的参考图相比，最大通道差从 90 降到 1。岩石没有跨越两种绕向的共享顶点，这次分组自然也解释不了上一章的岩石差异。"
  },
  "29": {
    "blocks": [
      {
        "rev": "78802a01b",
        "path": "render/src/pathtrace/shaders/resolve.wgsl",
        "line": 178,
        "code": "        var corners: vec4<f32>;\n        let diagonals = array(vec2<i32>(-1, -1), vec2<i32>(1, -1), vec2<i32>(1, 1), vec2<i32>(-1, 1));\n        for (var i = 0; i < 4; i++) {\n            var ignored: vec3<f32>;\n            let sample = load_accum_texel(clamp(ip + diagonals[i], vec2<i32>(0), last),\n                false, false, &ignored);\n            if composite && sample.a < 1.0 {\n                return rgb;\n            }\n            corners[i] = detail_brightness(resolve_display(sample.rgb * resolve_params.exposure.x, resolve_params.modes.x));\n        }\n        let diag_slopes = (center - corners) * sign(residual);\n        let diag_turns = min(diag_slopes.xy, diag_slopes.zw);",
        "notes": [
          [
            2,
            "依次取左上、右上、右下、左下。这个排列让第一个角和第三个角相对，第二个和第四个相对。"
          ],
          [
            5,
            "在画面边缘把坐标限制到有效范围，避免取到画面之外的颜色。"
          ],
          [
            7,
            "合成透明背景时，只要一个角没有完全覆盖，就返回中心原色，避免把背景颜色拖进轮廓。"
          ],
          [
            10,
            "先应用曝光和显示曲线，再取加权亮度的平方根。后面的线条判断和中心像素使用同一套亮度尺度。"
          ],
          [
            13,
            "两条对角线分别取相对两侧中较弱的变化。亮线和暗线已通过上一行的符号统一了方向。"
          ]
        ]
      },
      {
        "rev": "78802a01b",
        "path": "render/src/pathtrace/shaders/resolve.wgsl",
        "line": 193,
        "code": "        let across = max(ridge, max(diag_turns.x, diag_turns.y));\n        let axial_cost = 0.5 * (abs(slopes.xz) + abs(slopes.yw));\n        let diag_cost = 0.5 * (abs(diag_slopes.xy) + abs(diag_slopes.zw));\n        let costs = min(axial_cost, diag_cost);\n        let along = min(costs.x, costs.y);\n        let line = max(across - along, 0.0);\n        let cmin = min(corners.xy, corners.zw);\n        let cmax = max(corners.xy, corners.zw);\n        let range = max(high, max(cmax.x, cmax.y)) - min(low, min(cmin.x, cmin.y));\n        // Fade out weak evidence and high-contrast 3x3 neighborhoods.\n        let fade = smoothstep(0.006, 0.025, line) * (1.0 - smoothstep(0.18, 0.34, range));\n        let thread = fade * min(7.0 * abs(residual), 6.0 * line);\n\n        // Bound the excursion and keep dark lines off black.\n        let limit = min(0.10, 0.45 * center);\n        let boost = support * min(5.0 * abs(residual), 3.5 * ridge);\n        delta = sign(residual) * max(abs(delta), min(limit, resolve_params.exposure.y * max(boost, thread)));",
        "notes": [
          [
            1,
            "取水平、竖直和两条对角线中最强的双侧反差，估计横跨细纹时能看到多大的起伏。"
          ],
          [
            5,
            "每个方向都算中心和两侧的平均绝对差。最小的一项就是沿纹路走时仍然存在的变化。"
          ],
          [
            6,
            "用横跨的起伏减去沿线的变化。孤点朝哪边看都一样突兀，差值趋近于零。"
          ],
          [
            11,
            "第一项给有充分方向证据的线条放行，第二项在九格亮度跨度从 0.18 增至 0.34 时把新增强度逐渐压到零。"
          ],
          [
            17,
            "旧的横竖增强和新的细纹增强取较大值，再限制额外改动的幅度。两者都认出同一条线时不会重复相加。"
          ]
        ]
      }
    ],
    "math": "细纹分数 line = max(across − along, 0)。设中心亮度为 0.50，沿左上到右下的两个邻点都是 0.50，其余六点为 0.40。横跨线条的反差为 0.10，沿线变化是 0，得分 0.10。把对角两点也降到 0.40，中心便成了孤点。此时四个方向的变化都是 0.10，得分降为 0。",
    "why": "日落树皮的斜纹现在有了额外增益。复测在 8 位显示图上用左、上两个亮度差的平方和开根号来衡量反差，平均梯度从 20.56 增至 24.55，约增 19.4%。这个指标也会响应噪声。16 和 64 SPP 的差异同时增至 4.23 级，不能把所有新增反差都算作恢复的木纹。"
  },
  "30": {
    "blocks": [
      {
        "rev": "a3121863b",
        "path": "render/src/pathtrace/denoise_oidn.rs",
        "line": 343,
        "code": "        const MIN_PIXELS_PER_WORKER: usize = 128 * 1024;\n        let chunks = pixels.len() / MIN_PIXELS_PER_WORKER;\n        let workers = if chunks < 2 {\n            1\n        } else {\n            chunks.min(4).min(cpu_threads())\n        };\n        if workers == 1 {\n            return condition_viewport_chunk(pixels, albedo, normals, premultiplied, cancel);\n        }\n        let size = pixels.len().div_ceil(workers);\n        let mut albedo = albedo.unwrap_or_default().chunks_mut(size);\n        let mut normals = normals.unwrap_or_default().chunks_mut(size);\n        std::thread::scope(|scope| {\n            let mut handles = Vec::with_capacity(workers - 1);\n            let (first, rest) = pixels.split_at_mut(size);\n            let first_albedo = albedo.next();\n            let first_normals = normals.next();",
        "notes": [
          [
            1,
            "先估算够分几份，每份至少按 131,072 个像素计算。小图直接在当前线程处理，免去创建线程的开销。"
          ],
          [
            6,
            "工作线程总数既受可用 CPU 资源限制，也有 4 个的上限。这个数字只控制像素准备阶段。"
          ],
          [
            11,
            "用向上取整的除法计算块长，剩下最后一小段也能覆盖。各张引导图按同一块长切开，保持坐标对齐。"
          ],
          [
            14,
            "限定并行任务的作用域，所有线程都要在它结束前退出。这样后面把图像交给过滤器时，就不会还有线程在改像素。"
          ],
          [
            16,
            "第一块留给当前线程，连同对应的反照率和法线一起取出。其余块才需要新线程。"
          ]
        ]
      },
      {
        "rev": "a3121863b",
        "path": "render/src/pathtrace/denoise_oidn.rs",
        "line": 317,
        "code": "        for (index, pixel) in pixels.iter_mut().enumerate() {\n            if index % 16384 == 0 {\n                check_cancelled(cancel)?;\n            }\n            let rgb = condition_color(*pixel, premultiplied)?;\n            pixel[..3].copy_from_slice(&rgb);\n            let coverage = if premultiplied { pixel[3] } else { 1. };\n            if let Some(values) = &mut albedo {\n                values[index] = condition_guide(values[index], coverage, 0., 1.)?;\n            }\n            if let Some(values) = &mut normals {\n                values[index] = condition_guide(values[index], coverage, -1., 1.)?;\n            }\n        }",
        "notes": [
          [
            2,
            "每个分块从局部索引 0 开始检查，之后每 16,384 个像素检查一次。收到取消信号时，问号会把错误传给调用方。"
          ],
          [
            6,
            "只回写前三个颜色通道，第 4 个分量仍然是原来的覆盖率，后面处理引导图还要用到它。"
          ],
          [
            7,
            "颜色已乘过覆盖率时，需要把相同的覆盖率传给引导图处理函数。否则按完全覆盖计算。"
          ],
          [
            9,
            "反照率每个分量的范围是 0 到 1。下方法线分量可以指向负轴，必须允许 −1 到 1，不能用相同的截断范围。"
          ]
        ]
      }
    ],
    "math": "设图像有 N 个像素，能用的并行工作线程数为 C。对 960 × 600 的快照，⌊N/131,072⌋ = 4。若 C ≥ 4，就分为 4 块，每块 144,000 个像素。后台同时编译时，预处理中位耗时的降幅为 (6.67 − 3.19)/6.67 ≈ 52.2%。按整段 453.10 毫秒估算，即使省掉全部预处理，也只占约 1.47%。",
    "why": "图里暗面的颗粒变化展示了 OIDN 的作用。判断并行整理像素有没有改变画面，要比较两个版本降噪后的同一帧，含预热的 252 次输出都与对应基线逐字节相同。CPU 全段中位数只少了 1.67 毫秒。两段计时分别取中位数，不能直接把预处理省下的毫秒数从整段扣除。"
  }
});
