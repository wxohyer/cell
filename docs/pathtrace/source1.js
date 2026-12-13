Object.assign(lessons, {
  "1": {
    "blocks": [
      {
        "rev": "660a3cdf7",
        "path": "frontend/asset_preview/src/trace_recipe_preview.rs",
        "line": 91,
        "code": "        const MAX_PIXELS: f64 = 3840. * 2160.;\n        let fit = (f64::from(limit.min(8192)) / w.max(h))\n            .min((MAX_PIXELS / (w * h)).sqrt())\n            .min(1.);\n        let physical = |v: f64| {\n            let px = if fit < 1. {\n                (v * fit).floor()\n            } else {\n                v.ceil()\n            };\n            px.max(1.) as u32\n        };\n        let display = (physical(w), physical(h));",
        "notes": [
          [
            1,
            "总像素上限约为 829 万。这里的 w、h 已经乘过屏幕缩放倍数，单位是物理像素。"
          ],
          [
            2,
            "先让长边同时满足设备上限和 8192 的限制，再检查面积。宽高共用一个缩放系数，画面比例得以保留。"
          ],
          [
            7,
            "缩小时向下取整，避免越过上限。无需缩小时向上取整，覆盖视口边缘的零碎像素。"
          ],
          [
            13,
            "display 决定输出纹理有多大。下一段再决定实际追踪的网格有多密。"
          ]
        ]
      },
      {
        "rev": "660a3cdf7",
        "path": "frontend/asset_preview/src/trace_recipe_preview.rs",
        "line": 104,
        "code": "        let (x, y) = (f64::from(display.0), f64::from(display.1));\n        let mut factor = f64::from(scale);\n        if moving {\n            // Aim for one interactive quantum per moving view. Never increase\n            // the user's chosen sampling scale, even on small viewports.\n            let pixels = render::core::gpu_work::GpuWorkPriority::Interactive.pixel_quantum();\n            factor = (factor * 0.5).min((f64::from(pixels) / (x * y)).sqrt());\n        }\n        let dim = |v: f64| {\n            if moving {\n                (v * factor).floor().max(1.) as u32\n            } else {\n                (v * factor).round().max(1.) as u32\n            }\n        };\n        Some(Self {\n            sample: [dim(x), dim(y)],\n            display,",
        "notes": [
          [
            2,
            "factor 从用户所选比例起步。相机停稳后跳过下面的运动分支，就能按原比例重新采样。"
          ],
          [
            6,
            "这个版本给交互任务的一批额度是 262,144 个像素。它限制一次要覆盖的面积，每条路径要算多久还取决于场景。"
          ],
          [
            7,
            "宽高减半和一批能算完是两道限制。取较小值，视口很大时还要再缩。"
          ],
          [
            17,
            "sample 是射线实际出发的网格。它和下一行的 display 可以有不同尺寸。"
          ]
        ]
      }
    ],
    "math": "设显示宽高为 W、H，所选比例为 s，一批容纳 P 个像素。宽高都乘 r，面积变成 WHr²。要让 WHr² ≤ P，运动时取 r = min(s/2, √(P/(WH)))。代入 1648 × 1062、s = 1、P = 262144，得 r ≈ 0.3870，两边各自向下取整得到 637 × 411。",
    "why": "把两张轮胎图都放到 960 × 600 查看。65% 那张的每一行只有 624 个独立采样位置，插值要靠相邻结果补齐空缺。即使在这些位置继续增加 SPP，合在一起的沟纹也难以分开。静止时恢复密网格，前轮反差由 22.40 升到 41.34，代价是同样 64 SPP 下相机样本总数约为原来的 2.37 倍。"
  },
  "2": {
    "blocks": [
      {
        "rev": "53d771c78",
        "path": "render/src/pathtrace/shaders/denoise_atrous.wgsl",
        "line": 197,
        "code": "    let spp_p = max(center.w, 1.0);\n    let luma_p = dn_log_luma(center.rgb);\n    let step_decay = 1.0 / (1.0 + 0.12 * f32(step_size - 1));\n    let sigma_l = max((denoise_params.weights.x / sqrt(spp_p)) * step_decay, 0.04);\n    // After the first pass the irradiance estimate is less noisy. Wider taps\n    // can still cross a narrow contact shadow on a single, uniform surface.\n    // Tighten the relative contrast threshold as samples and tap spacing grow.\n    let contrast_limit = max(0.08, 1.15 * inverseSqrt(spp_p * f32(step_size)));\n    let contrast_scale = select(0.0, 1.0 / contrast_limit, step_size > 1);",
        "notes": [
          [
            1,
            "取中心像素已累积的样本数，最低按 1 算。下一行的亮度经过 log₂(1 + 亮度) 压缩，减少极亮值的影响。"
          ],
          [
            4,
            "sigma_l 控制绝对亮度差带来的衰减。样本越多、取样间隔越宽，对差异的容忍度越小。"
          ],
          [
            8,
            "这道新增限制关注相对反差。阈值最低为 0.08，避免样本很多时连微小起伏也得不到平滑。"
          ],
          [
            9,
            "WGSL 的 select 在条件成立时取第二个值。步长为 1 时取 0，先让邻近像素一起降噪。"
          ]
        ]
      },
      {
        "rev": "53d771c78",
        "path": "render/src/pathtrace/shaders/denoise_atrous.wgsl",
        "line": 252,
        "code": "            let luma_q = dn_log_luma(sample_q.rgb);\n            let dl = abs(luma_p - luma_q);\n            // The floor keeps near-black noise from acting as an edge. The\n            // fourth power leaves small differences on flat surfaces alone.\n            let contrast = contrast_scale * dl / (luma_p + luma_q + 0.04);\n            let contrast2 = contrast * contrast;\n            let w_l = exp(-dl / sigma_l - contrast2 * contrast2);\n\n            let w = dn_kernel_weight(dx) * wy * w_n * w_a * w_l;\n            sum_rgb += sample_q.rgb * w;\n            sum_w += w;",
        "notes": [
          [
            2,
            "dl 是中心和邻居的对数亮度差。相同的绝对差，在暗部可能对应更强的相对反差。"
          ],
          [
            5,
            "除以两边亮度之和，再用上段的阈值归一化。分母加 0.04，可防止近黑处的微小噪声被放大。"
          ],
          [
            7,
            "连续平方两次得到四次方。低反差区域保留较大权重，隔着阴影边界的亮地权重迅速趋近于零。"
          ],
          [
            9,
            "空间距离、朝向、底色和亮度四项共同决定贡献。累加颜色时也累加权重，稍后相除得到加权平均。"
          ]
        ]
      }
    ],
    "math": "记样本数为 N、步长为 d。d > 1 时阈值 t = max(0.08, 1.15/√(Nd))。取 N = 64、d = 8，得 t = 0.08。设相对反差为 c，新增权重为 exp(−(c/t)⁴)。c = 0.04 时权重约 0.939，c = 0.16 时只剩约 0.000000113。",
    "why": "右轮下的窄暗带和亮地共享同一块地面的法线与底色，最后一轮却能读到 16 像素外的亮地。限制远处亮像素的贡献后，轮下明暗差由 43.73 恢复到 73.67。另测亮地噪声仍为 0.38，说明这组参数在该区域还保留了平滑能力。"
  },
  "3": {
    "blocks": [
      {
        "rev": "2a77ce815",
        "path": "frontend/asset_preview/src/trace_recipe_preview.rs",
        "line": 71,
        "code": "    fn detail_strength(self, spp: u32) -> f32 {\n        if self.sample != [self.display.0, self.display.1] {\n            return 0.0;\n        }\n        0.40 * (spp.saturating_sub(4).min(12) as f32 / 12.0)\n    }",
        "notes": [
          [
            2,
            "只有采样和显示一一对应时，四邻域才直接对应屏幕上的一圈像素。放大预览跳过这一步。"
          ],
          [
            5,
            "saturating_sub 让前 4 个样本的结果停在 0，min(12) 让后续增长最多持续 12 个样本。"
          ]
        ]
      },
      {
        "rev": "2a77ce815",
        "path": "render/src/pathtrace/shaders/resolve.wgsl",
        "line": 117,
        "code": "    let offsets = array(vec2<i32>(-1, 0), vec2<i32>(1, 0), vec2<i32>(0, -1), vec2<i32>(0, 1));\n    for (var i = 0; i < 4; i++) {\n        let sample = textureLoad(denoised_src, clamp(ip + offsets[i], vec2<i32>(0), last), 0);\n        if composite && sample.a < 1.0 {\n            return rgb;\n        }\n        let y = detail_brightness(display_map(sample.rgb * resolve_params.exposure.x, resolve_params.modes.x));\n        low = min(low, y);\n        high = max(high, y);\n        sum += y;\n    }\n    // Reject flat-field grain and keep edges within their existing extrema.\n    let weight = resolve_params.exposure.y * smoothstep(0.025, 0.10, high - low);\n    let delta = clamp((center - 0.25 * sum) * weight, max(low - center, -0.055), min(high - center, 0.055));\n    let gain = 1.0 + delta / max(center, 0.04);\n    let peak = max(rgb.r, max(rgb.g, rgb.b));\n    return rgb * min(gain * gain, 1.0 / max(peak, 0.001));\n}",
        "notes": [
          [
            1,
            "只看左、右、上、下。读取位置被限制在图像内，边缘像素不会越界。"
          ],
          [
            4,
            "合成背景时，只要一个邻居未完全覆盖，立即保留中心颜色，避免背景参与轮廓锐化。"
          ],
          [
            7,
            "先套用显示曲线，再取加权亮度的平方根。low、high 的初值是中心亮度，sum 只累加四个邻居。"
          ],
          [
            13,
            "最大与最小亮度相差不到 0.025 时不增强，达到 0.10 才用足当前强度。"
          ],
          [
            14,
            "中心比四邻平均亮多少，就按比例再提亮。增量既要落在局部极值以内，绝对值也不能超过 0.055。"
          ],
          [
            17,
            "因为前面用平方根度量亮度，回到 RGB 时增益要平方。再按最大颜色通道限制增益，防止高光越界。"
          ]
        ]
      }
    ],
    "math": "设 N 为 SPP，强度 a = 0.40 × min(max(N − 4, 0), 12)/12。N = 10 时 a = 0.20。若中心亮度为 0.60，四邻为 0.40、0.45、0.50、0.65，平均为 0.50，局部范围足够大。增量为 (0.60 − 0.50) × 0.20 = 0.02，增强后为 0.62。若中心本就是局部最高点，增量上限就为 0。",
    "why": "银色轮辐的明暗过渡可以变陡，轮胎外侧的亮峰却不能再向上抬。前轮反差从 41.11 升至 44.09，平地噪声仍为 0.38。这里用的是同一批路径，锐化能强调已采到的边缘，无法找回第 1 阶段低分辨率漏掉的纹路。"
  },
  "4": {
    "blocks": [
      {
        "rev": "7d3915570",
        "path": "render/src/pathtrace/shaders/resolve.wgsl",
        "line": 107,
        "code": "fn resolve_display(rgb: vec3<f32>, profile: u32) -> vec3<f32> {\n    if profile != 2u {\n        return display_map(rgb, profile);\n    }\n    // Bound extreme HDR values before the quadratic fit. WGSL matrices\n    // are column-major. Both transforms operate on linear RGB.\n    let scene = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1e15));\n    let input_matrix = mat3x3<f32>(\n        vec3<f32>(0.59719, 0.07600, 0.02840),\n        vec3<f32>(0.35458, 0.90834, 0.13383),\n        vec3<f32>(0.04823, 0.01566, 0.83777)\n    );\n    let output_matrix = mat3x3<f32>(\n        vec3<f32>(1.60475, -0.10208, -0.00327),\n        vec3<f32>(-0.53108, 1.10813, -0.07276),\n        vec3<f32>(-0.07367, -0.00605, 1.07602)\n    );\n    let x = (input_matrix * scene) / 0.6;\n    let fit = (x * (x + 0.0245786) - 0.000090537) /\n              (x * (0.983729 * x + 0.432951) + 0.238081);\n    return clamp(output_matrix * fit, vec3<f32>(0.0), vec3<f32>(1.0));\n}",
        "notes": [
          [
            2,
            "曲线编号 2 才进入这条预览分支。其他选项仍走原来的显示函数，便于用同一份累积结果对照。"
          ],
          [
            7,
            "先压住负值和极大的 HDR 值，让后面分子、分母的二次运算保持在可表示范围内。"
          ],
          [
            8,
            "WGSL 按列填写矩阵。第一行取三列各自的第一个数，红色输出也会受到绿色、蓝色输入的影响。"
          ],
          [
            18,
            "把线性 RGB 换到拟合曲线使用的空间，三个通道再分别除以 0.6。这个校准相当于把曲线输入放大约 1.67 倍。"
          ],
          [
            19,
            "这里的乘法和除法逐通道执行。输入很大时分子和分母都近似与 x² 成正比，输出增长逐渐变慢。"
          ],
          [
            21,
            "转回显示用的线性 RGB，再把各通道限制在 0 到 1。存成屏幕图像时还要考虑颜色编码。"
          ]
        ]
      }
    ],
    "math": "对中性灰 (0.18, 0.18, 0.18)，输入矩阵每行之和为 1，因此每个通道 x = 0.18/0.6 = 0.30。把 x 代入代码中的分式，分子约 0.09728，分母约 0.45650，相除得 0.2131。输出矩阵每行之和也接近 1，结果仍接近中性灰。这里算的是线性值，不能直接和截图的 0–255 读数比较。",
    "why": "切换两图时，先用固定的车灯和轮辐位置对齐，再看白色外壳和轮胎。曲线改变了同一批光能映射到屏幕的亮度，暗端第 5 百分位从 36.6 降到 29.5，亮端第 99 百分位也从 223.9 降到 217.1。矩形包含少量背景，这组数字只描述该取景下的显示差异。"
  },
  "5": {
    "blocks": [
      {
        "rev": "c5e00bfba",
        "path": "render/src/pathtrace/shaders/bsdf.wgsl",
        "line": 101,
        "code": "        let ln = ln0 * w + ln1 * hit.bary.x + ln2 * hit.bary.y;\n        var wn = normalize(transform_dir3x4(nr0, nr1, nr2, ln));\n        // Match the geometric normal: front_face already uses world winding.\n        let mirrored = (scene_geo[ibase + 10u].x & 1u) != 0u;\n        if hit.front_face == mirrored {\n            wn = -wn;\n        }\n        shading_n = wn;\n    }",
        "notes": [
          [
            1,
            "按交点在三角形内的位置混合三个顶点法线，得到局部法线 ln。"
          ],
          [
            2,
            "nr0 到 nr2 是法线矩阵的三行，表示实例线性变换的逆转置。normalize 消除变换后多出的长度。"
          ],
          [
            5,
            "正背面已经按世界空间的顶点绕序判定。非镜像背面和镜像正面需要反向，另外两种组合保持原向。"
          ]
        ]
      },
      {
        "rev": "c5e00bfba",
        "path": "render/src/pathtrace/shaders/bsdf.wgsl",
        "line": 114,
        "code": "    let lt = lt0 * w + lt1 * hit.bary.x + lt2 * hit.bary.y;\n    // The oriented normal already accounts for reflection. Keep both UV axes\n    // fixed on the back face by undoing only the face flip in the cross product.\n    let t_sign = select(-1.0, 1.0, bitcast<f32>(scene_geo[b0 + 3u].y) >= 0.0)\n        * select(-1.0, 1.0, hit.front_face);\n    // Tangents follow surface displacements (A), not normals (inverse transpose).\n    let wr0 = bitcast<vec4<f32>>(scene_geo[ibase]);\n    let wr1 = bitcast<vec4<f32>>(scene_geo[ibase + 1u]);\n    let wr2 = bitcast<vec4<f32>>(scene_geo[ibase + 2u]);\n    let transformed_t = transform_dir3x4(wr0, wr1, wr2, lt);\n    var world_t = transformed_t - shading_n * dot(shading_n, transformed_t);\n    if dot(world_t, world_t) > 1e-12 * dot(transformed_t, transformed_t) {\n        world_t = normalize(world_t);\n    } else {\n        world_t = build_orthonormal_basis(shading_n)[0];\n    }\n    let world_b = normalize(cross(shading_n, world_t)) * t_sign;",
        "notes": [
          [
            1,
            "用同一组插值权重得到局部切线 lt。它描述沿纹理横轴走一步时，表面位置怎样变化。"
          ],
          [
            4,
            "切线附带的正负号记录纹理坐标系的方向，下一行补偿背面翻转。镜像对法线的影响在上段已经处理。"
          ],
          [
            10,
            "wr0 到 wr2 来自实例的正向变换。板沿横向拉长时，切线的横向分量也应拉长。"
          ],
          [
            11,
            "点积给出切线沿法线方向的分量。减去这一部分，把插值及数值误差造成的偏离投回切平面。"
          ],
          [
            15,
            "投影后若长度几乎为零，直接归一化会不稳定，改用由法线构造的备用切线。"
          ],
          [
            17,
            "用叉积求出同时垂直于法线、切线的副切线，再乘上纹理方向符号。"
          ]
        ]
      }
    ],
    "math": "令 A 表示横向放大 3 倍的变换，局部切线 T = (1, 1, 0)，法线 N 与它垂直。表面位移变成 AT = (3, 1, 0)，倾角为 arctan(1/3) ≈ 18.4°。若误用逆转置，切线会变成 (1/3, 1, 0)，倾角约 71.6°。法线恰好需要逆转置，因为 (A⁻ᵀN)·(AT) = N·T = 0，变换后仍垂直。",
    "why": "法线贴图的同一处斜纹沿切线扰动，切线偏转会让反射方向一起改变。把光源、相机和采样种子固定，用顶点预先拉伸的板作参照，板心 RGB 平均绝对误差从 28.28 降到 0.002。几何形状相同，亮带的位置也应相合，这比单看哪一张更亮更有说服力。"
  },
  "6": {
    "blocks": [
      {
        "rev": "2f743b4b3",
        "path": "render/src/pathtrace/atlas.rs",
        "line": 68,
        "code": "    fn try_insert(&mut self, rw: u32, rh: u32) -> Option<(u32, u32)> {\n        if rw > self.width || rh > self.height {\n            return None;\n        }\n        let mut best = None;\n        for (i, &(x, _, _)) in self.nodes.iter().enumerate() {\n            if x > self.width - rw {\n                break;\n            }\n            let mut width_left = rw;\n            let mut y = 0u32;\n            for &(_, span, top) in &self.nodes[i..] {\n                y = y.max(top);\n                if y > self.height - rh {\n                    break;\n                }\n                if span >= width_left {\n                    // Rank only complete fits, lowest first and then leftmost.\n                    let candidate = (y, x, i);\n                    if best.is_none_or(|previous| candidate < previous) {\n                        best = Some(candidate);\n                    }\n                    break;\n                }\n                width_left -= span;\n            }\n        }\n\n        let (best_y, best_x, idx) = best?;\n        let new_node = (best_x, rw, best_y + rh);\n        self.nodes.insert(idx, new_node);",
        "notes": [
          [
            2,
            "先确认贴图宽高没有超过整页。这样后面的无符号减法始终有意义。"
          ],
          [
            7,
            "轮廓线段按横坐标递增。这个起点右侧的空间若已不足，后续起点也都不够宽。"
          ],
          [
            13,
            "候选矩形横跨几段轮廓时，底边必须高于或贴住最高的一段，否则会压到已放好的图。"
          ],
          [
            14,
            "先比较剩余高度。触顶失败只结束当前起点的试探，无需用一个极大的整数代表失败。"
          ],
          [
            17,
            "只有横跨的线段已经覆盖所需宽度，才把这个位置交给下一行的排序逻辑。"
          ],
          [
            19,
            "元组先比高度，再比横坐标，最后比线段下标。没有合格候选时 best 始终是 None。"
          ],
          [
            29,
            "问号让空结果直接返回给上层。到下一行做加法时，已经证明新顶边不会越过本页。"
          ]
        ]
      },
      {
        "rev": "2f743b4b3",
        "path": "render/src/pathtrace/atlas.rs",
        "line": 234,
        "code": "        for (layer_idx, page) in pages.iter_mut().enumerate() {\n            if let Some((x, y)) = page.try_insert(w, h) {\n                placed = Some(PlacedRect {\n                    layer: layer_idx as u32,\n                    x,\n                    y,\n                    width: w,\n                    height: h,\n                });\n                break;\n            }\n        }\n        if placed.is_none() {\n            if pages.len() as u32 >= max_layers {\n                return Err(\"Material texture atlas exceeds max 2D array layers\".into());\n            }\n            let layer_idx = pages.len() as u32;\n            let mut page = SkylinePage::new(page_w, page_h);\n            let (x, y) = page\n                .try_insert(w, h)\n                .ok_or(\"Texture exceeds atlas page dimensions\")?;\n            pages.push(page);",
        "notes": [
          [
            1,
            "按顺序询问各层。某一层找不到矩形，外层循环还会试下一层。"
          ],
          [
            13,
            "只有所有现存层都失败时才考虑新建一层。达到设备上限就给出明确错误。"
          ],
          [
            19,
            "新层再按原始宽高插入，成功后才把新层加入列表。这里没有自动缩小遮罩。"
          ]
        ]
      }
    ],
    "math": "设一页高度为 H，贴图高度为 h，候选底边为 y。先确认 h ≤ H，再检查 y ≤ H − h，就能在做加法前保证 y + h ≤ H。若 H = 4096、h = 2048，y = 2048 恰好能放下，y = 2049 就必须跳过。旧标记 4294967295 已是 u32 最大值，再加任何正高度都会溢出。",
    "why": "左图是缩小遮罩后才得到的对照，旧版原尺寸输入在装箱时就失败了。修复后 24 张贴图分布在两层，2048 × 2048 的遮罩本身仍在第 0 层。验收时要检查每张图的层号、边界和相互重叠情况，仅凭地面淡出效果很难发现装箱错误。"
  },
  "7": {
    "blocks": [
      {
        "rev": "8e90b1255",
        "path": "render/src/pathtrace/shaders/rng.wgsl",
        "line": 112,
        "code": "    if rng_use_sobol {\n        // Scramble per pixel, stable across samples and dispatches. The dither\n        // tile alone would repeat every 64 pixels in both screen directions.\n        rng_pixel_seed = murmur_hash(seed ^ murmur_hash(pixel.y * params.dims_tile.x + pixel.x));\n        let bn_coord = vec2<i32>(pixel % vec2<u32>(64u));\n        rng_blue_dither = textureLoad(blue_noise_tex, bn_coord, 0);\n    }\n}",
        "notes": [
          [
            1,
            "下面的逐像素扰动只在 Sobol 采样模式下启用。"
          ],
          [
            4,
            "把行号乘画面宽度再加列号，得到整幅图中的像素编号。与种子一起做哈希，同一像素跨批次沿用相同扰动。"
          ],
          [
            5,
            "小图仍按 64 取余。相距 64 像素的两点可以查到同一纹理值，但上行生成的像素种子已能将它们区分开。"
          ]
        ]
      },
      {
        "rev": "8e90b1255",
        "path": "render/src/pathtrace/shaders/rng.wgsl",
        "line": 160,
        "code": "// Closest-hit and shadow queries can test several Blend surfaces in one\n// bounce. A fixed phase shift of the same Sobol draw biases layer coverage.\nfn rand_alpha() -> f32 {\n    if rng_alpha_used {\n        return rng_counter4(RNG_DIM_ALPHA).x;\n    }\n    rng_alpha_used = true;\n    return rand1(RNG_DIM_ALPHA);\n}",
        "notes": [
          [
            4,
            "同一次反弹可能先查询最近的表面，再沿阴影射线遇到别的透明层。两种查询共用这个标志。"
          ],
          [
            5,
            "若已做过透明判断，推进 PCG 伪随机状态再取值，打破相邻判断之间固定的相移。"
          ],
          [
            7,
            "首次判断先标记本轮已用，再取该维度的首个值。进入下一次反弹会清除此标志。"
          ]
        ]
      }
    ],
    "math": "两层都透过一半，独立时透过率为 0.5² = 0.25。直接复用同一个数会得到 0.5。旧版 Sobol 模式在同一次求交中还做了固定平移。设首次判断用 u，第二次取 u + 0.618034 的小数部分。若第一层通过，u ≥ 0.5，第二个数便是 u − 0.381966。要再通过须 u ≥ 0.881966，均匀抽样下只有约 11.8% 能穿过两层。",
    "why": "地面横向相距 64 像素的起伏相关系数从 0.5805 降到 0.0014，检验的是重复图案。两层遮挡还需要单独验证，目标是看到约四分之一的背景。即使把有固定相移的序列采得很密，仍会收敛到错误的透过率。"
  },
  "8": {
    "blocks": [
      {
        "rev": "9e08abeba",
        "path": "render/src/pathtrace/shaders/rng.wgsl",
        "line": 165,
        "code": "fn rand_alpha() -> f32 {\n    if !rng_use_sobol || rng_alpha_used {\n        return rng_counter4(RNG_DIM_ALPHA).x;\n    }\n    rng_alpha_used = true;\n    return rng_sobol4(RNG_DIM_NEE_UV).z;\n}\n\n// Share one unshifted Sobol point per bounce: xy samples the emitter,\n// z tests the first Blend surface, w selects the light. A screen shift\n// would split the strata at the opacity and light selection thresholds.\nfn rand_light() -> vec3<f32> {\n    if rng_use_sobol {\n        return rng_sobol4(RNG_DIM_NEE_UV).xyw;\n    }\n    let pick = rng_counter4(RNG_DIM_NEE_SELECT).x;\n    return vec3<f32>(rng_counter4(RNG_DIM_NEE_UV).xy, pick);\n}",
        "notes": [
          [
            2,
            "只有开启 Sobol 且本次反弹首次测试半透明时，才会执行下面的联合采样。后续测试继续用上一阶段的 PCG。"
          ],
          [
            6,
            "取四维点的第三个坐标 z 做首次覆盖判断。记下这里的维度标识 RNG_DIM_NEE_UV。"
          ],
          [
            14,
            "同一个像素、样本序号、反弹和维度标识会重建同一点。这里取 x、y、w 三项，避开已给透明度的 z。"
          ],
          [
            16,
            "关闭 Sobol 时保留独立的伪随机取值路径，四次覆盖所有组合的保证只适用于上面的分支。"
          ]
        ]
      },
      {
        "rev": "9e08abeba",
        "path": "render/src/pathtrace/shaders/lights.wgsl",
        "line": 490,
        "code": "    let draw = rand_light();\n    let u = draw.z;\n    let ruv = draw.xy;\n\n    if u < probs.x && probs.x > 0.0 {\n        let sub_u = u / probs.x;\n        ls = sample_analytic_light(origin, sub_u, ruv);\n        ls.pdf *= probs.x;\n        return ls;\n    }\n    if u < probs.x + probs.y && probs.y > 0.0 {\n        let sub_u = (u - probs.x) / probs.y;\n        ls = sample_emissive_triangle_tree(origin, sub_u, ruv);\n        ls.pdf *= probs.y;\n        return ls;\n    }\n    if probs.z > 0.0 {\n        ls = sample_environment_light(ruv);\n        ls.pdf *= probs.z;\n        return ls;",
        "notes": [
          [
            2,
            "draw 只有三个分量。它的 z 来自原四维点的 w，决定光源类别。接下来用 x、y 在光源内部选位置或方向。"
          ],
          [
            6,
            "若先落入占比 probs.x 的区间，除以这个占比即可把区间重新展开到 0 至 1，交给该类光源继续选择。"
          ],
          [
            14,
            "发光三角形的条件概率密度还要乘选中这一类的概率。分层改变取样位置，积分仍需按真实概率加权。"
          ],
          [
            18,
            "环境光分支使用同一对坐标 ruv 选择方向。只有环境光时，仍可让方向和覆盖判断搭配均匀。"
          ]
        ]
      }
    ],
    "math": "设两盏等权灯 A、B 在无遮挡时分别贡献 4 和 1，两者都只有一半机会透过。目标是 (4 + 1) × 0.5 = 2.5。每次只选一盏，要除以选中概率 0.5。若四次都是 A 挡、A 挡、B 过、B 过，均值为 (0 + 0 + 2 + 2)/4 = 1。四种组合各一次则为 (0 + 8 + 0 + 2)/4 = 2.5。",
    "why": "两盏灯的算例要求等权、50% 覆盖和对齐的四样本组。图中实际用环境光，未降噪地面的亮度均方根误差从 2.0222 降至 1.5270。标准降噪后的全图误差却从 2.2570 微升至 2.2602，所以应分别报告采样效果和最终显示效果。"
  },
  "9": {
    "blocks": [
      {
        "rev": "71a01b43d",
        "path": "render/src/pathtrace/shaders/denoise_atrous.wgsl",
        "line": 175,
        "code": "fn dn_line_support(ip: vec2<i32>, center: vec3<f32>) -> f32 {\n    let size = vec2<i32>(denoise_params.dims_step.xy);\n    let axes = array(vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(1, 1), vec2<i32>(1, -1));\n    let l = dn_luma(center);\n    var closest = l + 0.04;\n    for (var i = 0; i < 4; i++) {\n        let axis = axes[i];\n        let edge = abs(axis);\n        if any(ip < edge) || any(ip + edge >= size) {\n            continue;\n        }\n        let a = textureLoad(ping_in, ip - axis, 0);\n        let b = textureLoad(ping_in, ip + axis, 0);\n        if min(a.w, b.w) > 0.0 {\n            closest = min(closest, max(abs(dn_luma(a.rgb) - l), abs(dn_luma(b.rgb) - l)));\n        }\n    }\n    return 1.0 - smoothstep(0.08, 0.20, closest / (l + 0.04));\n}",
        "notes": [
          [
            3,
            "按水平、垂直和两条对角线依次检查。每个方向都看中心两边相反的两个邻居。"
          ],
          [
            9,
            "必须能同时读到两端。若有一端落在图外，就跳过整个方向，避免把边界当成一条连续亮线。"
          ],
          [
            14,
            "两端都要有有效数据。只亮一边无法证明亮线穿过中心。"
          ],
          [
            15,
            "先用 max 取这一对里差得更多的一端，再用 min 找两端都最接近中心的方向。孤立亮点很难找到这样的一对。"
          ],
          [
            18,
            "把差值换成相对差。低至 0.08 时给满分，达到 0.20 时保护归零，中间平滑过渡。"
          ]
        ]
      },
      {
        "rev": "71a01b43d",
        "path": "render/src/pathtrace/shaders/denoise_atrous.wgsl",
        "line": 329,
        "code": "    var detail = raw_fg;\n    if (denoise_params.dims_step.w & 4u) != 0u {\n        var lo = filtered.rgb;\n        var hi = filtered.rgb;\n        let offsets = array(vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(-1, 0), vec2<i32>(0, -1));\n        let last = vec2<i32>(denoise_params.dims_step.xy) - vec2<i32>(1);\n        for (var i = 0; i < 4; i++) {\n            let q = textureLoad(ping_in, clamp(ip + offsets[i], vec2<i32>(0), last), 0);\n            if q.w > 0.0 {\n                lo = min(lo, q.rgb);\n                hi = max(hi, q.rgb);\n            }\n        }\n        detail = clamp(raw_fg, lo * demod, hi * demod);\n    }\n    let final_fg = mix(detail, remod, blend);\n    let out_rgb = select(final_fg, final_fg * raw.a, premult);",
        "notes": [
          [
            3,
            "先让上下界都等于滤波后的中心，再用四邻扩展范围。这里按 RGB 各通道分别计算。"
          ],
          [
            9,
            "只纳入有有效样本的邻居，避免空白区域把下界拉到零。"
          ],
          [
            14,
            "把亮度范围乘回中心的材质因子 demod，得到和原始前景颜色可直接比较的范围，再把极端值截到边界上。"
          ],
          [
            16,
            "标准档 blend 为 0.92，第二项滤波结果占 92%，第一项受限制的细节占 8%。这个顺序决定了混合比例。"
          ]
        ]
      }
    ],
    "math": "设中心亮度 L = 0.96，一对邻居为 0.93 和 1.01，较大偏差为 0.05。除以 L + 0.04 得 0.05，低于 0.08，方向检查给满分。另看最后一轮的一个颜色通道，若滤波值为 0.50，邻域范围为 0.48 至 0.52，原始亮点为 1.50，先把它压到 0.52。输出为 0.92 × 0.50 + 0.08 × 0.52 = 0.5016，直接混回则会升至 0.58。",
    "why": "前一段让细杆上的连续亮线在第一轮获得保护，后一段减少最后一轮带回的孤立亮点。地面细碎起伏的标准差从 0.2660 降至 0.2434，另测金属亮带的两列均值仍接近 214。四个方向只能检验局部连续性，亮线末端或急转弯处可能缺少成对邻居。"
  },
  "10": {
    "blocks": [
      {
        "rev": "36242bd3b",
        "path": "render/src/pathtrace/shaders/rng.wgsl",
        "line": 150,
        "code": "fn rng_sample4(effect: u32) -> vec4<f32> {\n    if !rng_use_sobol {\n        return rng_counter4(effect);\n    }\n    let base = rng_sobol4(effect);\n    // The per-pixel scramble already decorrelates camera rays. An additive\n    // screen shift would split the pixel's aligned Sobol subcells.\n    if effect == RNG_DIM_CAMERA {\n        return base;\n    }\n    let rot = f32(rng_bounce_idx * 8u + effect) * 0.61803398875;\n    return fract(base + fract(rng_blue_dither + vec4<f32>(rot)));\n}",
        "notes": [
          [
            2,
            "关闭 Sobol 时直接走 PCG。下面关于对齐子格的推导只适用于 Sobol 分支。"
          ],
          [
            5,
            "按像素和样本序号取已扰动的四维点。每个像素有自己的序列，同一像素的分层结构仍然保留。"
          ],
          [
            8,
            "相机在这里提前返回，避免后面的屏幕平移把点推过子格边界。其他经过这条通用路径的维度仍可使用平移。"
          ],
          [
            12,
            "fract 只保留小数部分。例如 0.97 加 0.08 会绕回 0.05，落点从最右一列跳到最左一列。"
          ]
        ]
      },
      {
        "rev": "36242bd3b",
        "path": "render/src/pathtrace/shaders/megakernel.wgsl",
        "line": 71,
        "code": "    rng_init(seed, pixel, prev_samples, sampling_mode);\n\n    let cam_u = rand2(RNG_DIM_CAMERA);\n    var jitter = cam_u;\n    if !mask_box {\n        // Tent filter reconstruction around pixel center (0.5, 0.5) inside [-0.5, 0.5] support.\n        let tx = select(1.0 - sqrt(2.0 - 2.0 * cam_u.x), sqrt(2.0 * cam_u.x) - 1.0, cam_u.x < 0.5);\n        let ty = select(1.0 - sqrt(2.0 - 2.0 * cam_u.y), sqrt(2.0 * cam_u.y) - 1.0, cam_u.y < 0.5);\n        jitter = clamp(vec2<f32>(0.5 + 0.5 * tx, 0.5 + 0.5 * ty), vec2<f32>(0.0), vec2<f32>(1.0));\n    }\n\n    var ray_orig = vec3<f32>(0.0);\n    var ray_dir = vec3<f32>(0.0, 0.0, -1.0);\n    generate_camera_ray(pixel, jitter, &ray_orig, &ray_dir);",
        "notes": [
          [
            1,
            "把这个像素此前已经完成的样本数传给初始化函数。分批执行时从上次结束的位置接着取点。"
          ],
          [
            3,
            "rand2 取相机维度的前两个坐标，分别表示像素内部的横向和纵向位置。"
          ],
          [
            5,
            "Box 滤波保留原坐标。另一条 Tent 分支会把采样点更多地集中到中心，不能直接套用等面积子格的结论。"
          ],
          [
            14,
            "像素编号和格内偏移共同决定相机射线。后续与场景求交，才知道这次是否命中天线。"
          ]
        ]
      }
    ],
    "math": "设第 i 条射线命中时 Iᵢ = 1，否则为 0。Box 滤波下覆盖率估计为 ΣIᵢ/N，N 是射线数。像素内位置 (u, v) 属于第 (⌊4u⌋, ⌊4v⌋) 格。若一个直角只遮住右上角横纵各 1/4 的区域，面积为 1/4 × 1/4 = 1/16。对齐的 16 个点每格一个，恰好命中一次，覆盖率为 0.0625。",
    "why": "车顶细杆斜穿子格时，同一格内的点仍可能落在边缘任意一侧。645 个轮廓像素的 16 SPP 覆盖率误差下降约 18.6%，标准降噪后的边缘亮度误差只下降 1.57%。亮度还取决于命中后的材质与照明，覆盖率改善不能单独预测最终灰度。"
  }
});
