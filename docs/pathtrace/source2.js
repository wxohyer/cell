Object.assign(lessons, {
  "11": {
    "blocks": [
      {
        "rev": "23cfe98dd",
        "path": "render/src/pathtrace/shaders/resolve.wgsl",
        "line": 143,
        "code": "    for (var i = 0; i < 4; i++) {\n        let sample = textureLoad(denoised_src, clamp(ip + offsets[i], vec2<i32>(0), last), 0);\n        if composite && sample.a < 1.0 {\n            return rgb;\n        }\n        let y = detail_brightness(resolve_display(sample.rgb * resolve_params.exposure.x, resolve_params.modes.x));\n        low = min(low, y);\n        high = max(high, y);\n        sum += y;\n    }",
        "notes": [
          [
            2,
            "依次读左、右、上、下四格。clamp 把越界坐标压回图内，画面最左列向左取样时会再读一次自己。"
          ],
          [
            3,
            "合成时，邻格的覆盖率只要没到 1 就返回中心原色。黑白两块不透明面板的交界两侧都能等于 1，还要接着检查反差。"
          ],
          [
            6,
            "先让邻格经过与中心相同的曝光和显示曲线，再取加权亮度的平方根。low 和 high 从中心值开始，sum 只加四个邻格。"
          ]
        ]
      },
      {
        "rev": "23cfe98dd",
        "path": "render/src/pathtrace/shaders/resolve.wgsl",
        "line": 155,
        "code": "    let span = high - low;\n    let detail = smoothstep(0.025, 0.10, span) * (1.0 - smoothstep(0.10, 0.22, span));\n    let weight = resolve_params.exposure.y * detail;\n    let delta = clamp((center - 0.25 * sum) * weight, max(low - center, -0.055), min(high - center, 0.055));\n    let gain = 1.0 + delta / max(center, 0.04);\n    let peak = max(rgb.r, max(rgb.g, rgb.b));\n    return rgb * min(gain * gain, 1.0 / max(peak, 0.001));\n}",
        "notes": [
          [
            2,
            "两个 smoothstep 相乘。第一项让极浅的变化保持原样，第二项在跨度超过 0.10 后逐渐减弱锐化，达到 0.22 时归零。"
          ],
          [
            4,
            "中心减去四邻均值得到要增强的明暗差。clamp 同时要求变化不超过 0.055，且更新后的亮度仍在五点范围内。"
          ],
          [
            5,
            "分母至少取 0.04，防止暗部的微小变化带来很大的倍率。先前对亮度开过平方根，乘回 RGB 时要把倍率平方。"
          ],
          [
            7,
            "三个颜色通道共用一个倍率，再由最亮的通道限制上界，避免只有一个通道溢出而改变颜色。"
          ]
        ]
      }
    ],
    "math": "设中心感知亮度 C = 0.50，四邻为 0.40、0.46、0.50、0.56。跨度为 0.16，正好在 0.10 与 0.22 中间，平滑过渡函数在中点取 0.5。锐化强度取 0.40 时，权重为 0.40 × 1 × 0.5 = 0.20。四邻均值为 0.48，所以增量为 (0.50 − 0.48) × 0.20 = 0.004。若最暗邻格降到 0.30，跨度变为 0.26，增量反而归零。",
    "why": "白板上的斜线横穿像素时，中间灰记录了黑边占了多大面积。把它推向纯白或纯黑，会让边界看似跳到相邻一格。保护大跨度区域后，沿线误差波动减少约 28%。这个开关也会放过反差很大的真实细纹，所以还要检查旁边的浅刻线。"
  },
  "12": {
    "blocks": [
      {
        "rev": "3c44dfdf8",
        "path": "render/src/pathtrace/shaders/megakernel.wgsl",
        "line": 459,
        "code": "            let a0 = textureLoad(output_target, ipixel, 4).x;\n            let a1 = textureLoad(output_target, ipixel, 5).x;\n            let a2 = textureLoad(output_target, ipixel, 6).x;\n            if blend_span != 0u {\n                // For two constant layers the first change of hit gives the\n                // full albedo difference. Bound the filter by this observed\n                // variation rather than assuming black over white.\n                let d = abs(guide_albedo - vec3<f32>(a0, a1, a2));\n                let span = min(1.0, max(d.x, max(d.y, d.z)));\n                blend_span = max(blend_span, 1u + u32(ceil(span * 254.0)));\n            }",
        "notes": [
          [
            1,
            "a0、a1、a2 从反照率引导图读出之前的 RGB 均值。采样时用它们与这一次碰到的表面底色比较。"
          ],
          [
            4,
            "0 代表还没遇过随机半透明层。遇过的像素即使暂时只看见同一层，也会先标成 1。"
          ],
          [
            8,
            "逐通道取绝对差，再选最大的差。即便两层只有红色不同，也能留下这次跳变的记录。"
          ],
          [
            10,
            "把 0 到 1 的差值向上量化为 0 到 254，加 1 把 0 留给从未遇过叠层的像素。只保留迄今最大的一次变化。"
          ]
        ]
      },
      {
        "rev": "3c44dfdf8",
        "path": "render/src/pathtrace/shaders/denoise_atrous.wgsl",
        "line": 317,
        "code": "            let other_span = textureLoad(sample_count_src, q, 0).r >> BLEND_SHIFT;\n            if other_span == 0u {\n                continue;\n            }\n            // One pixel may not yet have sampled the rarer layer.\n            let contrast = f32(max(span, other_span) - 1u) / 254.0;\n            let limit = min(0.08, 1.25 * contrast / spp);\n            let neighbor = dn_load_guide(q, false);\n            if neighbor.coverage < 1.0 || neighbor.normal_length < 0.9999 ||\n                dot(guide.normal, neighbor.normal) < 0.9999 ||\n                any(abs(neighbor.albedo - guide.albedo) > vec3<f32>(limit)) {\n                continue;\n            }\n            let w = select(1.0, 2.0, dx == 0 || dy == 0);\n            sum += w * neighbor.albedo;\n            weight += w;\n        }\n    }\n    return sum / weight;\n}",
        "notes": [
          [
            2,
            "遍历中心周围八格时，跳过从未遇到叠层的邻格。中心已在循环前以权重 4 加入。"
          ],
          [
            6,
            "两格中取较大的变化量。若较少出现的那一层暂时只被一格采到，另一格仍可借用这个估计。"
          ],
          [
            9,
            "覆盖率、平均法线长度和法线点积都要通过检查。任一颜色通道的差超过 limit，也会执行 continue 跳过这一格。"
          ],
          [
            14,
            "水平和竖直相邻的格子权重是 2，斜角格子是 1。最后除以真正通过检查的权重之和，避免边界因少算邻居而变暗。"
          ]
        ]
      }
    ],
    "math": "记两层的反照率差为 D，样本数为 N。若一格比邻格多命中上层一次，均值相差 D/N。代码给这个差值留出 25% 余量，得到上限 min(0.08, 1.25D/N)。例如较大的编码值为 128，则 D = (128 − 1)/254 = 0.5。色差 0.02 在 16 SPP 时低于 0.0391，到了 64 SPP 却超过 0.0098，会被排除。",
    "why": "展台从灰到黑的渐变很缓，一格之内的跳动可能只来自两层命中次数不同。降噪后的光照再乘回底色时，平滑这部分底色就能让颗粒减少约 86%。车身选区只变了约 0.4%，右下角仍有白点，提示还要单独查某次采样带来的强光。"
  },
  "13": {
    "blocks": [
      {
        "rev": "1cb8ed429",
        "path": "render/src/pathtrace/shaders/denoise_atrous.wgsl",
        "line": 198,
        "code": "fn dn_peak_weight(state: u32, irr: vec3<f32>, guide: GuideSample) -> f32 {\n    let mean = max(dn_luma(irr * dn_demod_factor(guide.albedo)), 1e-5);\n    let ratio = blend_peak_luma(state) / mean;\n    let fraction = ratio / max(f32(state & SAMPLE_COUNT_MASK), 1.0);\n    return smoothstep(2.5, 5.0, ratio) * smoothstep(0.07, 0.18, fraction);\n}",
        "notes": [
          [
            2,
            "把滤波输入的光照乘回底色因子，估计平均亮度。下限 0.00001 让近黑像素也能安全做除法。"
          ],
          [
            3,
            "从状态字中读出粗略的单次峰值，除以平均亮度。比值接近 1 意味着最亮的样本也没有比平时亮多少。"
          ],
          [
            4,
            "用掩码只取低 17 位的采样数。再除一次，就把“峰值是均值的几倍”换成“峰值占累计亮度的几成”。"
          ],
          [
            5,
            "两项分别在 2.5 到 5 倍、7% 到 18% 之间逐渐开启。任一项为零，乘积就为零。"
          ]
        ]
      },
      {
        "rev": "1cb8ed429",
        "path": "render/src/pathtrace/shaders/denoise_atrous.wgsl",
        "line": 302,
        "code": "            var w_l = exp(-dl / sigma_l - contrast2 * contrast2);\n            // Use the brighter tap's confidence in both directions. A noisy\n            // dark neighbor must not pull down a persistent narrow reflection.\n            if layered && guide_q.coverage == 1.0 && guide_q.normal_length >= 0.9999 &&\n                ndot >= 0.9999 && dot(da, da) < 0.01 {\n                let state_q = textureLoad(sample_count_src, q, 0).r;\n                if (state_q >> BLEND_SHIFT) != 0u {\n                    let peak_q = dn_peak_weight(state_q, sample_q.rgb, guide_q);\n                    w_l = mix(w_l, 1.0, select(peak_p, peak_q, luma_q > luma_p));\n                }\n            }\n\n            let w = dn_kernel_weight(dx) * wy * w_n * w_a * w_l;",
        "notes": [
          [
            1,
            "原来的亮度权重随亮度差增大而减小。这样能保住轮廓，也容易把孤立白点当成需要保护的边缘。"
          ],
          [
            4,
            "layered 只在标准档首轮且超过 4 个样本时才可能为真。邻格也须完整覆盖，与中心朝向和底色接近，并带有叠层记录。"
          ],
          [
            9,
            "比较两格时，取较亮一侧的峰值权重。若亮侧是持续高光，即使暗侧偶有异常采样，也不会因此把高光拉暗。"
          ],
          [
            13,
            "mix 只把亮度权重向 1 拉近。距离、法线和底色权重仍参与乘法，邻格并不会得到同等票数。"
          ]
        ]
      }
    ],
    "math": "令 N 为样本数，μ 为平均亮度，P 为峰值估计。峰均比 r = P/μ，峰值占比 q = r/N。设 N = 16，两格平均亮度都为 1。一格有一次亮度为 16，其余全为 0，得到 r = 16、q = 1，两个权重都开满。另一格每次都是 1，得到 r = 1、q = 1/16，两个权重都为零。若原亮度权重为 0.1，前一格可放宽到 1，后一格仍是 0.1。",
    "why": "展台右下方的孤点会被周围相似的格子分摊，轮毂上持续出现的反光仍能连成线。16 SPP 时选区从 388 个亮点降到 0，统计用的“高于周围中位数 12 级”只在出图后用于计数。着色器实际看的是峰值占比，峰值又只保留了 7 位，接近阈值时只能粗略判断。"
  },
  "14": {
    "blocks": [
      {
        "rev": "94d1c079e",
        "path": "frontend/asset_preview/src/model_oidn.rs",
        "line": 217,
        "code": "        if self.finish.stage == Stage::Uploading && self.job.tracer.has_denoised_image() {\n            self.finish.stage = Stage::Displayed;\n            self.last_model_resolve = None;\n            return true;\n        }\n        let Some(worker) = &self.finish.worker else {\n            return false;\n        };\n        let result = match worker.rx.try_recv() {\n            Err(TryRecvError::Empty) => return false,\n            Err(TryRecvError::Disconnected) => Err(\"OIDN worker disconnected\".into()),\n            Ok(result) => result,\n        };",
        "notes": [
          [
            1,
            "上传中的画面要等渲染器确认整帧可用，状态才变为 Displayed。清空上一次显示记录，下一次绘制就会使用新图。"
          ],
          [
            9,
            "try_recv 查询工作线程的返回通道。若还没有结果，立刻返回，视口可以继续显示 GPU 实时图。"
          ],
          [
            11,
            "通道断开和暂时为空分开处理。前者意味着工作线程已经退出，继续等待也拿不到图。"
          ]
        ]
      },
      {
        "rev": "94d1c079e",
        "path": "frontend/asset_preview/src/model_oidn.rs",
        "line": 234,
        "code": "        if cancelled || self.finish.stage != Stage::Filtering {\n            return true;\n        }\n        if let Ok(image) = result\n            && self.job.is_complete()\n            && !self.job.cancelled\n            && !self.job.paused\n            && self.current_presentation().is_some()\n            && self.job.tracer.epoch() == image.epoch\n            && self.sampling_size == [image.width, image.height]\n            && self.job.present_denoised(Arc::new(image)).is_ok()\n        {\n            self.finish.stage = Stage::Uploading;\n        } else {\n            self.fallback(\"OIDN 不可用，保留实时效果\");\n        }",
        "notes": [
          [
            1,
            "先检查取消标记和当前所处阶段。用户在等待期间改变视角后，旧线程即使成功返回，也应丢弃它的结果。"
          ],
          [
            9,
            "epoch 标识这一轮采样。再比较宽高，避免把先前视角或另一个尺寸的结果套到当前视口上。"
          ],
          [
            11,
            "排入回传队列成功，只是进入 Uploading。下一次检查时，仍须通过上段代码的整帧确认。"
          ],
          [
            15,
            "过滤失败或不满足接收条件时回到实时显示。这个分支保留原先的预览，用户仍能继续观察模型。"
          ]
        ]
      }
    ],
    "math": "以不带额外接影层的回传为例，每像素有红、绿、蓝、覆盖率四个平面值，每值 4 字节。宽 960 的一行共 960 × 4 × 4 = 15,360 字节。每批最多 4 MiB，能放下 ⌊4,194,304 / 15,360⌋ = 273 行。600 行可分为 273 + 273 + 54，恰好三批。如果当帧剩余上传额度更少，就要分更多批。",
    "why": "若第一批传完就切换，轮胎与地面可能分处两种降噪结果里。等整帧就绪再显示，才能在相同采样和锐化下判断差别。地面起伏少了约 72%，轮下阴影更清楚，轮纹对比却损失约 28%。因此看完左侧平地，还要移到轮胎上检查细纹。"
  },
  "15": {
    "blocks": [
      {
        "rev": "a8280c6d5",
        "path": "render/src/pathtrace/shaders/bsdf.wgsl",
        "line": 175,
        "code": "    let filter_glossy = params.light_weights.w;\n    if filter_glossy > 0.0 && max_roughness_seen > 0.0 {\n        roughness = max(roughness, min(max_roughness_seen * filter_glossy, 1.0));\n    }\n    surf.roughness = clamp(roughness, 0.02, 1.0);\n    // No independent diffuse roughness is authored. Use the Lambert limit of\n    // EON so neither the metallic-roughness map nor FilterGlossy alters it.\n    surf.diffuse_roughness = 0.0;",
        "notes": [
          [
            2,
            "上一段路径如果已经过粗糙表面，旧版二次反射过滤会给当前镜面粗糙度设一个下限。这里保留了这一处理。"
          ],
          [
            5,
            "把合并过贴图与过滤影响的镜面粗糙度限制在 0.02 到 1 之间，供 GGX 使用。"
          ],
          [
            8,
            "旧代码把surf.roughness乘 0.5 后赋给漫反射。材质没有提供独立的漫反射粗糙度，这里固定为 0。"
          ]
        ]
      },
      {
        "rev": "a8280c6d5",
        "path": "render/src/pathtrace/shaders/bsdf.wgsl",
        "line": 415,
        "code": "fn eval_eon_diffuse(nv: f32, nl: f32, vh: f32, color: vec3<f32>, diff_rough: f32) -> vec3<f32> {\n    if diff_rough < 1e-4 {\n        return color * INV_PI;\n    }\n    let rho = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));\n    let a = 1.0 / (1.0 + (0.5 - 2.0 / (3.0 * PI)) * diff_rough);\n    let vl = 2.0 * vh * vh - 1.0;\n    let s = vl - nv * nl;\n    let s_over_t = select(s, s / max(max(nv, nl), 1e-6), s > 0.0);\n    let single = (color * INV_PI) * a * (1.0 + diff_rough * s_over_t);",
        "notes": [
          [
            1,
            "nv 和 nl 分别是法线与观察方向、入射光方向的点积。vh 是观察方向与半程向量的点积。"
          ],
          [
            2,
            "漫反射粗糙度为 0 会进入这个提前返回的分支。直接用底色除以 π，求值时无需读取观察方向。"
          ],
          [
            8,
            "旧版会往下走，用视角和光照方向计算 s。只改镜面粗糙度也会通过下一项里的 diff_rough 改变漫反射。"
          ]
        ]
      }
    ],
    "math": "朗伯漫反射项 f = ρ/π，ρ 是单个通道的反照率。为什么要除以 π？斜入射的光按入射角余弦加权。把单位半球的每一小片面积都乘这个余弦，正好得到它在底面上的投影。所有投影拼成半径为 1 的圆，面积为 π。除以 π 后，总反射比例就等于 ρ。若 ρ = 0.60，入射辐照度 E = 2，出射辐亮度为 fE = 1.2/π ≈ 0.382，换观察方向也一样。",
    "why": "旧版的第三、四球关掉镜面反射后，侧逆光亮带仍随镜面粗糙度而变，暴露出两项之间的联系。固定第四球的位置再改参数，整格 82,944 个像素保持一致，排除了球位不同的干扰。最右侧纯金属球没有漫反射，正好能检查这次修改有没有连带改变镜面效果。"
  },
  "16": {
    "blocks": [
      {
        "rev": "0bc33c238",
        "path": "render/src/pathtrace/shaders/bsdf.wgsl",
        "line": 70,
        "code": "fn glossy_roughness_floor(scatter: ScatterRecord) -> f32 {\n    let threshold = params.light_weights.w;\n    // Cosine-sampled paths (including SSS entry) already span a hemisphere.\n    // Retain their broad filter to suppress sparse caustics at low SPP.\n    if scatter.is_diffuse {\n        return min(threshold, 0.5);\n    }\n    // For glossy paths only broaden after unlikely directions, not merely\n    // because the previous surface was rough. Zero disables the filter.\n    if scatter.pdf >= threshold {\n        return 0.0;\n    }\n    return 0.5 * sqrt(1.0 - scatter.pdf / threshold);\n}",
        "notes": [
          [
            2,
            "threshold 是过滤强度。scatter.pdf 是上一次散射抽中该方向时使用的概率密度，密度可以大于 1。"
          ],
          [
            5,
            "漫反射方向原本就散布在半球上，单独采用最多 0.5 的下限，避免过窄的后续反射引入零星强光。"
          ],
          [
            10,
            "镜面方向的密度达到阈值时，本次不提高下限。阈值为 0 时也会提前返回，因此不会除以零。"
          ],
          [
            13,
            "返回的是后续材质的粗糙度下限。沿路径把它与之前的下限取最大值，材质本身更粗糙时仍用材质值。"
          ]
        ]
      },
      {
        "rev": "0bc33c238",
        "path": "render/src/pathtrace/shaders/structs.wgsl",
        "line": 191,
        "code": "fn clamp_path_contribution(contrib: vec3<f32>, path_depth: u32) -> vec3<f32> {\n    // Visible sources (0) and light after a single scatter (1) are direct.\n    // NEE counts its shadow segment so it agrees with a BSDF hit on that light.\n    let raw_limit = select(params.env_and_clamp.w, params.cam_forward_clamp_dir.w, path_depth <= 1u);\n    if raw_limit <= 0.0 {\n        return contrib;\n    }\n    let limit = raw_limit * 3.0;\n    let sum = abs(contrib.x) + abs(contrib.y) + abs(contrib.z);\n    if sum > limit {\n        return contrib * (limit / sum);\n    }\n    return contrib;\n}",
        "notes": [
          [
            4,
            "散射深度为 0 或 1 时选直接光上限。显式采样光源时要把通往光源的一段也计入，才能和反射射线碰到同一盏灯的计数一致。"
          ],
          [
            5,
            "上限为 0 表示关闭限幅。默认情况下，直接看到或经过一次散射看到的灯光可以保留原有强度。"
          ],
          [
            8,
            "上限乘 3 后再与三个通道绝对值之和比较。超限时对整个 RGB 向量乘同一比例，保留各通道的相对关系。"
          ]
        ]
      }
    ],
    "math": "设过滤强度 f = 0.5，上一次镜面方向的密度 p = 0.375。因为 p < f，本次给出的下限为 0.5 × √(1 − p/f) = 0.25。若沿途已有下限 0.10，球面原粗糙度 0.08，就取三者最大值 0.25。若 p 改为 0.6，本次给出 0，沿途下限仍为 0.10。高密度方向不会抹掉此前已有的过滤。",
    "why": "看倒影时，先分清两个动作。提高粗糙度下限会摊宽球面反光，限制单次贡献则直接削弱过亮样本。图中平面与球面共发生两次散射，仍会受间接光限幅。低采样下的异常亮点约少了 42%，高采样下亮区均值 1.324 也更接近关闭过滤时的 1.313。两项测量分别检查噪点和亮度偏移。"
  },
  "17": {
    "blocks": [
      {
        "rev": "20533b419",
        "path": "render/src/pathtrace/shaders/resolve.wgsl",
        "line": 188,
        "code": "    var fg_linear = vec3<f32>(0.0);\n    if coverage > 0.0 {\n        fg_linear = max(mean.rgb / coverage, vec3<f32>(0.0));\n    }\n\n    var mapped = clamp(mean.rgb, vec3<f32>(0.0), vec3<f32>(1.0));\n    if debug_mode == 0u {\n        mapped = resolve_display(fg_linear * scale, profile);\n        if resolve_params.exposure.y > 0.0 && coverage == 1.0 {\n            mapped = sharpen_detail(vec2<i32>(position.xy), mapped, composite);\n        }\n    }",
        "notes": [
          [
            2,
            "这里是验收报告注明的 Cell 基线。合成背景时，先去掉覆盖率对前景亮度的缩放。覆盖率为零时跳过除法。"
          ],
          [
            8,
            "先把线性前景乘曝光倍率，再用选定的显示曲线映射。比较时两端固定为 0 EV，避免把曝光差算作锐化差。"
          ],
          [
            9,
            "exposure.y 存放锐化强度。把它设为零，仍会执行上一行的显示映射，因此可保留一张只经过 OIDN 和显示映射的对照图。"
          ],
          [
            10,
            "Cell 在这里给完整覆盖的像素加锐化。Three 的 FSR 属于另一个渲染器，比较时单独开关它，再对两端导出的图做统计。"
          ]
        ]
      }
    ],
    "math": "在导出的 8 位 PNG 上，用 Y = 0.2126R + 0.7152G + 0.0722B 算每格亮度，不先转回线性光。对 N 个车身像素计算 MAE = Σ|Y₁ − Y₂|/N。假设两格分别相差 +8 和 −4 级，直接平均只剩 2 级，取绝对值再平均得到 (8 + 4)/2 = 6 级。实测的 N 是 53,042，只有全图 576,000 格的约 9.2%。",
    "why": "先看轮纹，再看仪器暗边。固定 Cell 锐化为 0.40，只打开 Three 的 FSR，车身 MAE 增加 10.03 − 4.13 = 5.90 级。两端都关闭锐化时的 4.04 级属于另一组比较。法线贴图区此时仍相差 7.45 级，还要查材质与光照。两端都没有无噪声真值可供裁决。"
  },
  "18": {
    "blocks": [
      {
        "rev": "48f81f8f0",
        "path": "render/src/pathtrace/shaders/resolve.wgsl",
        "line": 165,
        "code": "    let residual = center - 0.25 * sum;\n    var delta = clamp(residual * weight, max(low - center, -0.055), min(high - center, 0.055));\n    if !realtime {\n        // The host only enables detail on a planar source after final denoising.\n        // A thin line turns back on both sides along one axis. A step has\n        // no turn, and an isolated speck turns equally along both axes.\n        let slopes = (center - neighbors) * sign(residual);\n        let turns = max(min(slopes.xz, slopes.yw), vec2<f32>(0.0));\n        let ridge = max(turns.x, turns.y);\n        let direction = smoothstep(0.012, 0.045, abs(turns.x - turns.y));\n        let support = direction * (1.0 - smoothstep(0.30, 0.60, ridge));\n        // Allow a supported line to exceed the five-tap range, but bound\n        // the excursion by its weaker flank and keep dark lines off black.\n        let limit = min(0.10, 0.45 * center);\n        let boost = min(5.0 * abs(residual), 3.5 * ridge);\n        delta = sign(residual) * max(abs(delta), min(limit, resolve_params.exposure.y * support * boost));\n    }",
        "notes": [
          [
            1,
            "中心减去左右上下的均值，得到 residual。它的正负分别表示偏亮、偏暗。先按第 11 阶段的办法求出基础增量。"
          ],
          [
            3,
            "新增分支只处理完成帧。实时降噪图沿用基础增量，视角移动时不会额外强化颗粒。"
          ],
          [
            7,
            "用残差的符号统一亮线和暗线的方向。四个分量依次对应左、右、上、下。"
          ],
          [
            8,
            "xz 取左和上，yw 取右和下。逐分量求小值，恰好得到左右中较弱的一侧、上下中较弱的一侧，再将负值清零。"
          ],
          [
            10,
            "横竖两项相差不到 0.012 时没有方向加成。对称孤点两项一样高，单边阶跃则两项都为零。"
          ],
          [
            11,
            "即使方向明确，较强的一项超过 0.30 后也会逐渐削弱支持度，达到 0.60 时完全关闭。"
          ],
          [
            16,
            "新增量受中心亮度和固定上限共同约束。与基础增量比较后只取绝对值较大的一个，避免重复叠加。"
          ]
        ]
      }
    ],
    "math": "假设一条竖直亮线的中心、上、下都是 0.50，左、右都是 0.42。四邻均值为 0.46，残差为 0.04。横向两侧都低 0.08，纵向两侧差为 0，方向支持度为 1。于是 boost = min(5 × 0.04, 3.5 × 0.08) = 0.20。强度 0.40 时增量为 0.08，低于上限 min(0.10, 0.45 × 0.50) = 0.10。中心可以越过邻域原最大值，达到 0.58。",
    "why": "旧版把中心限制在五点最大值以内，亮线本来就是最大值，继续调高强度也推不动。只给有方向的线条留一点过冲后，轮纹亮度差从 36.63 升至 45.39 级。原始图和 OIDN 图保持一致，增幅来自显示处理。本阶段只检查横竖两轴，倾斜细线若在两轴上响应相近，就可能漏掉。"
  },
  "19": {
    "blocks": [
      {
        "rev": "0c2514d95",
        "path": "frontend/asset_preview/src/trace_recipe_preview.rs",
        "line": 444,
        "code": "        let mut settings = data.settings();\n        // Only the transient model tab owns its source model as the preview asset.\n        // Leave the authorized input and authored recipe previews unchanged.\n        if data.key().version.asset == data.key().model.asset {\n            settings.hide_rect_lights_from_camera = true;\n            // Keep the first three hits, including the last possible OIDN guide fallback.\n            if settings.max_bounces > 3 {\n                settings.roulette_start = 2;\n                settings.conservative_roulette = true;\n            }\n        }",
        "notes": [
          [
            4,
            "只在当前预览资源就是源模型时进入。这样修改模型标签页的采样设置，不会把策略写到作者创建的渲染配方里。"
          ],
          [
            7,
            "反弹上限超过 3 才有机会省去后面的工作。上限更小时继续使用原来的设置。"
          ],
          [
            8,
            "命中索引从 0 数起，索引 2 对应第三次命中。在此之前先收集底色和法线，给降噪器保留必要的引导信息。"
          ]
        ]
      },
      {
        "rev": "0c2514d95",
        "path": "render/src/pathtrace/shaders/megakernel.wgsl",
        "line": 405,
        "code": "            // Only the continuation is sampled. Keep this vertex's emission, NEE and guides.\n            if bounce >= rr_start && bounce + 1u < max_bounces && (!conservative_rr || (is_aux && !med.is_active)) {\n                let peak = max(max(throughput.x, throughput.y), throughput.z);\n                var p_survive = clamp(peak, 0.05, 0.95);\n                if conservative_rr {\n                    // Limit the weight of rare survivors in dark indirect lighting.\n                    p_survive = sqrt(clamp(peak, 0.16, 1.0));\n                }\n                if p_survive < 1.0 {\n                    if rand1(RNG_DIM_ROULETTE) > p_survive {\n                        break;\n                    }\n                    throughput /= p_survive;\n                }\n            }",
        "notes": [
          [
            2,
            "只在后面还有反弹机会时抽签。保守模式还要求当前散射不透射、表面不属于纯金属镜面，并且没有活跃介质。"
          ],
          [
            3,
            "取路径权重三个通道中的最大值。只要还有一个颜色通道很强，就会给这条路径较高的存活率。"
          ],
          [
            7,
            "保守模式覆盖前面算出的普通存活率。先把权重夹在 0.16 到 1 之间，再开平方，存活率最低为 0.4。"
          ],
          [
            10,
            "随机数大于存活率就结束循环。先前已经累加的自发光与直接光仍留在本次采样中。"
          ],
          [
            13,
            "只有幸存路径会到达这行。把剩余权重除以存活率，补偿那些提前终止的路径，最多放大 2.5 倍。"
          ]
        ]
      }
    ],
    "math": "假设最大通道权重为 0.09，存活率 p = √min(1, max(0.16, 0.09)) = 0.4。设后续原本可贡献 X = 2，抽签后有 40% 的机会得到 2/0.4 = 5，另有 60% 得到 0。平均值仍为 0.4 × 5 = 2，方差却从 0 增到 0.4 × 5² − 2² = 6。这里固定了 X，只计算一次抽签额外引入的波动。",
    "why": "图中车底颗粒换了位置，单张图无法说明方差变大多少。用相同暗部区域比较四个独立种子，64 SPP 时采样省了 18.6% 的时间，原始暗部方差却升至 1.14 倍。把时间用来采到 76 SPP，方差比回到 0.991。这个折中只在本次模型和计时条件下得到验证。"
  },
  "20": {
    "blocks": [
      {
        "rev": "d6a2820f5",
        "path": "frontend/asset_preview/src/model_document_trace.rs",
        "line": 494,
        "code": "        let mut parameters = current.clone();\n        if !phase_changed && let Some(submitted) = &self.trace.parameters {\n            // Keep the exact request while the model producer applies camera and\n            // bounce edits. This also covers edits before the first reply arrives.\n            parameters.camera.clone_from(&submitted.camera);\n            parameters.trace.max_bounces = submitted.trace.max_bounces;\n            parameters.trace.diffuse_bounces = submitted.trace.diffuse_bounces;\n            parameters.trace.glossy_bounces = submitted.trace.glossy_bounces;\n            parameters.trace.roulette_start = submitted.trace.roulette_start;\n        }\n        if self.trace.parameters.as_ref() != Some(&parameters) {",
        "notes": [
          [
            1,
            "current 是当前预览参数。先复制一份，专门用来和已经发给宿主的场景请求比较。"
          ],
          [
            2,
            "只有场景阶段没有改变，且已有请求时，才能沿用旧请求。即使首份场景还在准备，也能避免中途再申请一份。"
          ],
          [
            6,
            "把反弹上限、漫反射上限、镜面上限和轮盘起点一起还原为请求时的值。实际采样另读最新设置。"
          ],
          [
            11,
            "比较仍会看到其他场景参数的变化。只改反弹次数时，这一组字段不再触发新的场景请求。"
          ]
        ]
      },
      {
        "rev": "d6a2820f5",
        "path": "frontend/asset_preview/src/trace_recipe_preview.rs",
        "line": 542,
        "code": "        let next = ModelSampling {\n            bounces: u32::from(controls.trace_bounces.clamp(1, 32)),\n            filter_glossy: controls.trace_filter_glossy.clamp(0.0, 1.0),\n            clamp_indirect: controls.trace_clamp_indirect(),\n        };\n        if self.model_sampling == Some(next) {\n            return;\n        }\n        self.model_sampling = Some(next);\n        let Some(data) = self.interest.data().cloned() else {\n            return;\n        };\n        let settings = self.effective_settings(&data);\n        let camera = self.model_camera.unwrap_or_else(|| data.camera());\n        if let Some(active) = &mut self.active\n            && !active.job.cancelled\n            && active.data.same_phase(&data)\n            && active.job.settings != settings\n        {\n            active.job.tracer.discard_pending_publication();\n            active.retarget_sampling(camera, settings, &data, active.sampling_size);\n            if let Some(wake) = &self.wake {\n                wake();\n            }\n        }",
        "notes": [
          [
            2,
            "读取最新控件值，把反弹上限限制在 1 到 32。反弹次数和两项抗噪设置一起决定是否要重新采样。"
          ],
          [
            6,
            "重复设置相同参数会直接返回。即使已经累积到 64 SPP，也不会因为再选一次 6 就清空。"
          ],
          [
            9,
            "先记住新设置，再检查场景数据是否就绪。这样首份场景尚未返回时做的调整也能保留。"
          ],
          [
            17,
            "只接手没有取消且与当前数据属于同一阶段的任务。还要确认真正生效的设置有变化，才会重新采样。"
          ],
          [
            20,
            "先撤下等待发布的旧结果，再让现有任务按新参数重新累积。复用已上传的模型、贴图和几何查询结构。"
          ]
        ]
      }
    ],
    "math": "1 MiB = 1,048,576 字节。旧场景还在使用时，新旧两份申请合计 555,595,234 字节，比 512 × 1,048,576 = 536,870,912 字节的上限多出 18,724,322 字节，约 17.86 MiB。把反弹次数从 6 减到 3 能缩短光路，却不会把同一个模型的三角形和贴图减半。",
    "why": "两图都是修复后的完成帧。3 次和 6 次反弹纳入的间接光不同，旧样本若混进新一轮，车底亮度就会依赖切换顺序。回到 6 次后逐像素复现初始图，说明这次测试没有可见残留。是否还曾重复申请场景要另看切换过程，采集的 266 条状态里都没有重新准备或超限报告。"
  }
});
