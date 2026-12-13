Object.assign(lessons, {
  "31": {
    "blocks": [
      {
        "rev": "cc6a00944",
        "path": "render/src/pathtrace/denoise_oidn/native/metal_probe.rs",
        "line": 215,
        "code": "    let mut sum = 0.;\n    let mut peak = 0.0f32;\n    for ((p, c), g) in raw.pixels.iter().zip(&cpu.pixels).zip(&gpu.pixels) {\n        assert_eq!(p[3].to_bits(), c[3].to_bits());\n        assert_eq!(p[3].to_bits(), g[3].to_bits());\n        for i in 0..3 {\n            let d = (c[i] - g[i]).abs();\n            assert!(d.is_finite());\n            sum += d as f64;\n            peak = peak.max(d);\n        }\n    }\n    let mae = sum / (N * 3) as f64;\n    // Loose regression guard for these fixtures, not a bit-exact backend contract.\n    assert!(\n        mae < 0.001 && peak < 0.1,\n        \"linear RGB MAE {mae}, peak {peak}\"\n    );",
        "notes": [
          [
            3,
            "按像素配对原始、CPU、Metal 三个缓冲。只有同一位置、同一份输入，差值才反映后端差异。"
          ],
          [
            4,
            "第 4 通道是透明度。逐位检查它未被降噪修改，随后只比较 RGB。"
          ],
          [
            7,
            "绝对值防止一处偏亮和另一处偏暗相互抵消。遇到非有限数先让测试失败。"
          ],
          [
            9,
            "用更高精度累加全图误差，同时保留单通道最坏值，避免小面积坏点被平均稀释。"
          ],
          [
            13,
            "每像素有三次比较。下面两个阈值只守住这批线性 RGB 测试的回归边界。"
          ]
        ]
      },
      {
        "rev": "cc6a00944",
        "path": "render/src/pathtrace/denoise_oidn/native/metal_probe.rs",
        "line": 256,
        "code": "                for spp in [16, 64] {\n                    let raw = frame(&root, &tag, spp);\n                    let cpu = || {\n                        let image = raw.clone();\n                        let t = Instant::now();\n                        let out = backend.denoise_viewport(image, &cancel).unwrap();\n                        (out, t.elapsed().as_secs_f64() * 1000.)\n                    };\n                    let mut gpu = || {\n                        let image = raw.clone();\n                        let t = Instant::now();\n                        let out = metal.denoise(image, &cancel, || {}).unwrap();\n                        (out, t.elapsed().as_secs_f64() * 1000.)\n                    };\n                    let ((a, tc), (b, tg)) = if round % 2 == 0 {\n                        (cpu(), gpu())\n                    } else {\n                        let g = gpu();\n                        (cpu(), g)\n                    };\n                    let (mae, peak) = compare(&raw, &a, &b);",
        "notes": [
          [
            2,
            "每档 SPP 只读取一次原始帧，两个后端分到内容相同的副本。"
          ],
          [
            5,
            "计时从复制后开始，换算到毫秒。这段计时不包括加载场景和渲染。"
          ],
          [
            15,
            "偶数轮先跑 CPU，奇数轮先跑 Metal，减轻固定先后顺序带来的偏差。"
          ],
          [
            21,
            "把时间和质量分开检查。跑得快也必须通过图像误差测试。"
          ]
        ]
      }
    ],
    "math": "设 N 为像素数，d 为每个色彩通道的绝对差。平均绝对误差 MAE = Σd ÷ (3N)，峰值 = max(d)。例如两个像素只有一个通道差 0.06，平均差为 0.01，峰值仍是 0.06。这里算的是线性 RGB，不能直接拿显示图的 8 位色阶差去套阈值。\n热跑中位耗时之比为 708.3 ÷ 102.1 ≈ 6.94。若把额外启动开销记为 C 毫秒，连续处理 n 帧的简化盈亏条件是 C + 102.1n < 708.3n，即 n > C ÷ 606.2。首次总耗时还包含实际过滤，不能整笔当作 C。",
    "why": "把分隔线移过树干细纹，留意细枝是否在某一侧消失。即使肉眼看不出变化，也只能说明两种结果接近，无法证明它们都接近无噪声真值。下方截图是单个场景，约 6.94 倍来自整批热跑中位数之比。首张图仍可能更慢，这正是下一节要把预热移出前台的原因。"
  },
  "32": {
    "blocks": [
      {
        "rev": "2c878b49f",
        "path": "frontend/asset_preview/src/model_oidn/metal.rs",
        "line": 222,
        "code": "        if a.job.paused\n            || a.job.cancelled\n            || a.job.settings.debug_mode != 0\n            || self.model_camera != Some(a.job.camera)\n            || self.model_viewport.map(|v| v.sample) != Some(a.sampling_size)\n            || a.current_presentation().is_none()\n            || !a\n                .last_model_resolve\n                .as_ref()\n                .is_some_and(|(_, done)| done.load(Ordering::Acquire))\n            || a.finish.metal.is_some()\n            || !matches!(a.finish.stage, super::Stage::Idle)\n            || !a.worker_idle()\n        {\n            return;\n        }\n        a.finish.metal = Some(Preparation {\n            size: a.sampling_size,\n            lane: Lane::start(a).ok(),\n        });",
        "notes": [
          [
            1,
            "任一条件成立就推迟预热。暂停、取消或查看调试通道时，不把设备时间花在最终降噪上。"
          ],
          [
            4,
            "相机和采样尺寸必须仍匹配当前任务。拖动期间旧尺寸的预热很可能白做。"
          ],
          [
            6,
            "先有可显示帧，再看最近一次图像合成是否已完成。Acquire 用来读取工作线程发布的完成标记。"
          ],
          [
            11,
            "已有准备记录或工作线程仍忙时直接返回，防止每帧重复启动。"
          ],
          [
            17,
            "记录本次尺寸。启动失败时 ok() 得到 None，后续仍可走 CPU。"
          ]
        ]
      },
      {
        "rev": "2c878b49f",
        "path": "frontend/asset_preview/src/model_oidn/metal.rs",
        "line": 34,
        "code": "fn has_filter_slot(submitted: usize, limit: usize) -> bool {\n    limit.saturating_sub(submitted) >= 3\n}",
        "notes": [
          [
            1,
            "submitted 是已提交量，limit 是调度额度，二者使用同一计数单位。"
          ],
          [
            2,
            "饱和减法在已超额时得到零，避免无符号下溢。至少空出三个名额才允许过滤工作占用一个。"
          ]
        ]
      },
      {
        "rev": "2c878b49f",
        "path": "frontend/asset_preview/src/model_oidn/metal.rs",
        "line": 174,
        "code": "    pub(super) fn try_dispatch(&self, task: Task) -> Option<Task> {\n        if !self.ready.load(Ordering::Acquire) || self.shutdown.load(Ordering::Acquire) {\n            return Some(task);\n        }\n        match self.tx.try_send(task) {\n            Ok(()) => None,\n            Err(mpsc::TrySendError::Full(task) | mpsc::TrySendError::Disconnected(task)) => {\n                Some(task)\n            }\n        }\n    }",
        "notes": [
          [
            2,
            "未准备好或正在退出，立即交还任务所有权。"
          ],
          [
            5,
            "try_send 不等待队列腾空，避免阻塞视口线程。"
          ],
          [
            6,
            "None 表示任务已转交，调用方手里没有剩余任务。队列满或断开则原样退回。"
          ]
        ]
      },
      {
        "rev": "2c878b49f",
        "path": "frontend/asset_preview/src/model_oidn.rs",
        "line": 167,
        "code": "        #[cfg(target_os = \"macos\")]\n        let task = if let Some(lane) = lane {\n            match lane.try_dispatch(task) {\n                None => return Ok(worker),\n                Some(task) => task,\n            }\n        } else {\n            task\n        };\n        std::thread::Builder::new()\n            .name(\"model-oidn\".into())\n            .spawn(move || task.cpu())\n            .map_err(|e| e.to_string())?;\n        Ok(worker)",
        "notes": [
          [
            3,
            "仅在 macOS 且已有 Metal 通道时尝试分发。"
          ],
          [
            4,
            "已交给 Metal 就返回工作句柄，避免同一帧再跑一遍 CPU。"
          ],
          [
            12,
            "未交出的快照在独立线程上执行 CPU 过滤。这里展示的是提交前回退，执行中故障另有处理。"
          ]
        ]
      }
    ],
    "math": "把队列额度写为 L，已提交量为 S，空位 F = max(0, L − S)。过滤占一个位置，另留两个给宿主，故 F − 1 ≥ 2。假设 L = 8，S = 5 时刚好能排入，S = 6 时就得让路。\n若预热耗时 W，从预热开始到采样结束有 T 的时间，两者能完全并行时，尚未完成的预热时间为 max(0, W − T)。例如 W 为 2 秒，T 只有 1.2 秒，等它会额外卡住 0.8 秒。本实现允许直接转 CPU，实际速度还取决于资源竞争和 CPU 耗时。",
    "why": "两张截图都完成了 16 轮，观察进度条下的后端名。左边缺插件仍有完整画面，右边由 Metal 完成。仅凭截图不能判断预热有没有阻塞，需对照代码中“已有画面”和“队列有空位”这两道检查。它们分别保护首次显示和后续交互。"
  },
  "33": {
    "blocks": [
      {
        "rev": "73fb33987",
        "path": "frontend/asset_preview/src/model_document_trace.rs",
        "line": 503,
        "code": "            // A size or SPP edit belongs to the live viewport. Keep the\n            // original qualification even while its first reply is pending.\n            let output = parameters.output.clone();\n            parameters.output.size = submitted.output.size;\n            parameters.output.samples_per_pixel = submitted.output.samples_per_pixel;\n            if &parameters != submitted {\n                parameters.output = output;\n            }\n        }\n        if self.trace.parameters.as_ref() != Some(&parameters) {",
        "notes": [
          [
            3,
            "先保留用户真正想要的输出配置。下一步只临时替换用于比较的字段。"
          ],
          [
            4,
            "借用已提交请求的尺寸和样本数，判断除这两项外还有没有其他差异。"
          ],
          [
            6,
            "若仍不相等，说明还改了别的内容，恢复完整输出参数交给原来的更新逻辑。"
          ],
          [
            10,
            "比较相等就可沿用原请求，首次返回尚未到达时也无需再准备一份场景。"
          ]
        ]
      },
      {
        "rev": "73fb33987",
        "path": "frontend/asset_preview/src/trace_recipe_preview.rs",
        "line": 541,
        "code": "    pub(crate) fn set_model_target(&mut self, target: u32) {\n        self.model_target = Some(target);\n        if let Some(a) = &mut self.active\n            && !a.job.cancelled\n            && a.job.target_spp != target\n        {\n            #[cfg(all(feature = \"pathtrace-denoise-oidn\", not(target_arch = \"wasm32\")))]\n            a.reset_final();\n            a.job.target_spp = target;\n            // Existing sweeps remain valid when extending the target. A lower\n            // limit cannot undo samples that have already been accumulated.\n            if a.job.completed_spp() > target {\n                a.job.tracer.discard_pending_publication();\n                a.job.reset(a.job.camera, a.job.settings);\n                a.retarget_sampling(\n                    a.job.camera,\n                    a.job.settings,\n                    &a.data.clone(),\n                    a.sampling_size,\n                );\n            }",
        "notes": [
          [
            2,
            "记录最新目标，尚无活动任务时也能保留用户的选择。"
          ],
          [
            7,
            "目标确实改变时，清理旧目标对应的完成帧降噪；此时仍保留路径累积。"
          ],
          [
            12,
            "比较已经完成的轮数与新目标。恰好等于目标时无需重算。"
          ],
          [
            13,
            "若累积过多，先阻止旧结果显示，再重置追踪器。"
          ],
          [
            18,
            "继续使用现有场景输入。重采光线和重新装载场景是两笔不同的开销。"
          ]
        ]
      }
    ],
    "math": "设已有 n 轮均值 A，新来的 m 轮均值 B，合并均值为 (nA + mB) ÷ (n + m)。例如 10 轮均值 0.4，再加 6 轮均值 0.8，最终为 0.55。反向却没有唯一解。样本 [0, 1] 和 [0.5, 0.5] 的均值都是 0.5，只看均值无法恢复第一个样本。\n512 MiB = 512 × 2²⁰ = 536,870,912 字节。原请求超出 18,839,506 字节，约 17.97 MiB。复用场景降低的是同时存活的资源总量，不能据此推算单个贴图的大小。",
    "why": "截图记录的是切换后回到 64 轮的终态。要验证复用，还要结合切换过程中的预算记录。目标从 64 降到 16 时，若只完成 10 轮就可以再算 6 轮；若已完成 64 轮则需要重采。改变分辨率会改变像素对应的光线，能保留场景数据也不代表可以沿用旧像素。"
  }
});
