# 次表面散射实际验收：2026-10-11

本证据针对 `codex/subsurface-scattering` 独立 worktree。HEAD 为
`7883292c133f2a592a44f44055781df7918a0caa`，继承 glass 未提交基线树
`3c8d4dfbb0b0c40b8e4445c42b1029a343025b1a`。继承部分不计为 SSS 增量。
作者参数、活动资格、体积 owner/栈、无内部 NEE 和光栅近似边界见
[SSS 合同](../../../../render/docs/subsurface-scattering.md)。

## 实际结果与范围

| 验证 | 实际结果 | 证明范围 |
| --- | --- | --- |
| 冻结指数自由程与 HG GPU probe | 两 ABI 各 1,944 组，最大绝对误差 6.343821934762239e-6 | 生产着色器函数；固定 atol/rtol=3e-5；事件、单位方向、finite 与错误 scopes |
| 完整 RenderJob | 6 场景 × 两 ABI = 12/12 通过 | Apple M4 Metal，16×16，256 SPP，D/G/总深度/RR 起点32；所有 invalid=0、所有像素256样本 |
| 独立 CPU analog walk | 每颜色100,000样本，30内部事件，cutoff均0 | 解析cube交点和每颜色吸收roulette，不调用Cell；与64总深度的旧种子参考数值完全相同 |
| Cycles 系数匹配体积参考 | 12组 Cell/Cycles 均值比较均通过，最大绝对差0.000539595 | 5.2.0 LTS / fbe6228777e7，CPU2线程，4096 SPP，32反弹，无降噪 |
| 光栅实际材质回读 | 1/1通过，1,352像素变化，关闭恢复字节相同 | 实际材质更新与角向漫反射近似；没有厚度或跨像素扩散验收 |

probe 和 Job 的两 ABI validation/OOM/internal scopes 均为 None，uncaptured为空。
GPU 原始样本、诊断和固定门检查见 [Job 汇总](gpu-summary.json)、
[probe 比较](probe-comparison.json)、[Cycles 比较](cycles-comparison.json)
和[光栅摘要](raster-summary.json)。这些是原始线性数值比较，图中只为显示转换到 sRGB。
白炉当前仅证明 MFP1、IOR1、受控cube；有限32深度造成的其它高光学厚度截断损失仍须另验。

## 系数与节点映射

| Cell 参数 | Cycles 实际设置 |
| --- | --- |
| radius RGB × scale | 当前矩阵scale=1，sigma_t=1/radius，cube边长2世界单位 |
| base RGB单次散射反照率a | sigma_s=a×sigma_t；sigma_a=(1-a)×sigma_t |
| HG g | Volume Scatter phase=HENYEY_GREENSTEIN，Anisotropy=g |
| scatter系数 | Density=max(sigma_t)，Color=sigma_s/Density |
| absorption系数 | Volume Absorption，Density=max(sigma_t)，Color=1-sigma_a/Density |
| 外壳 | 白色Glass BSDF，实际distribution=MULTI_GGX，roughness0、IOR1；此矩阵为无Fresnel反射的边界极限 |
| weight0普通closure | 独立Diffuse BSDF，roughness0、Color=a；Cell IOR1普通PBR没有介电高光 |
| weight0.5完整closure混合 | 分别渲染完整scatter与ordinary，在线性像素上按0.5凸混合；出口不再次选择MixShader |
| 环境／相机 | 单位白环境，无灯；orthographic scale0.25、位置(0,0,4)，cube外开始 |
| 输出 | 16×16，OPEN_EXR 32bit线性输出后重新读取；Raw、曝光0、gamma1，无降噪／adaptive |

这是均匀 HG 介质的显式系数对照。没有使用 Principled SSS 的颜色／半径重映射，
不能据此声称与完整 Principled SSS 等价；也未覆盖非单位IOR、粗糙界面或非均匀材质。
Cell无内部NEE，Cycles内部估计器可以使用不同采样策略；本矩阵比较同一受控模型的均值。

| case | Cell Compact4 RGB | Cycles RGB | 最大绝对差 |
| --- | --- | --- | --- |
| white | 1.000000, 1.000000, 1.000000 | 0.999980, 0.999980, 0.999980 | 0.000020 |
| absorb | 0.135219, 0.367565, 0.606011 | 0.135335, 0.367879, 0.606513 | 0.000502 |
| scatter | 0.811909, 0.549635, 0.312942 | 0.811733, 0.549096, 0.312610 | 0.000540 |
| forward | 0.812393, 0.540437, 0.297146 | 0.812420, 0.540206, 0.297032 | 0.000230 |
| backward | 0.813090, 0.565741, 0.337597 | 0.813309, 0.565733, 0.337650 | 0.000219 |
| mixed | 0.855592, 0.624388, 0.356416 | 0.855849, 0.624534, 0.356313 | 0.000257 |

Extended8同样通过，当前确定性输入下其raw数值与Compact4相同；全部12组见比较JSON。

![Cell与Cycles受控数值矩阵](cell-cycles-matrix.png)

![光栅实际材质与恢复](raster-comparison.png)

## 保留的问题与失败记录

- 初版Job要求64深度，正式tracer最大32，首轮在采样前报Invalid tracing settings。
  测试与参考同步32；生产预算、0.012比较门和0.015白炉门保持不变。
- Blender后台Render Result.pixels首轮返回空数组。改用写入32bit EXR再读取；原失败日志保留。
- Cycles报告closure估计66>64（ordinary为65>64）。官方
  [shader_graph.cpp](https://raw.githubusercontent.com/blender/blender/main/intern/cycles/scene/shader_graph.cpp)
  将每Volume节点按MAX_VOLUME_STACK_SIZE估算；
  [kernel/types.h](https://github.com/blender/blender/blob/main/intern/cycles/kernel/types.h)
  当前给出32，因此两个Volume节点加Glass2得到66。
  [scene.cpp](https://raw.githubusercontent.com/blender/blender/main/intern/cycles/scene/scene.cpp)
  把该估计夹到64，并说明混合和低权重通常会减少实际closure。
  这是从公开源码推断的保守估计解释，未对安装版实际closure分配做插桩。
  本场景只有一个均匀cube；Beer、独立CPU和最终均值检查未显示系数丢失。
  警告仍保留，不把源码推断当成实际closure统计。
- Extended8完整管线首次Metal编译约140秒，原始采样定位create_compute_pipeline/MTLCompiler，
  编译器CPU约99%；后续完成，总矩阵耗时154.47秒。未声称稳定性能已验收。
- Native GUI创建／编辑／撤销／保存关闭重开、实际Web运行和复杂SSS品质图尚未执行。
  已通过Project与Inspector语义回归，但它们不能替代窗口操作。

## 原始生成物与复现

可控生成物根：`/Volumes/App/codex/Cell-raytrace-qa/rt6/subsurface-scattering-01`。
实际目录分别为 `probe-resume-01`、`jobs-resume-02`、`raster-resume-01`、`cycles-resume-03`；
相应日志保留同名 `.log`。失败记录为 `jobs-resume-01.log`、`cycles-resume-01.log`，
原出口重复混合脚本保留 `cycles-reference-before-closure-fix.py`。

GPU测试入口：`pathtrace_subsurface_shader::subsurface_probe_actual_gpu_capture`、
`pathtrace_subsurface_jobs::subsurface_white_furnace_absorption_and_weight_jobs_two_abis`、
`static_scene_gpu::subsurface::subsurface_raster_material_changes_angular_diffuse_and_restores_neutral`，
均需显式 `--ignored`，并提供各自 `CELL_SUBSURFACE_*_OUTPUT` fresh目录。
Cycles执行 cycles_reference.py（`../../../../render/tests/fixtures/subsurface-v1/cycles_reference.py`），
使用 `Blender --background --threads 2 --python-exit-code 2 --python ... -- FRESH_DIR`。
固定捕获比較入口为 compare_captures.py（`../../../../render/tests/fixtures/subsurface-v1/compare_captures.py`）：
`--cell-jobs JOBS_DIR --cycles CYCLES_DIR --output FRESH_REPORT.json`；拒绝覆盖既有比较报告。

## 玻璃基线同步后的复核

上述实际GPU/Raster/Cycles捕获对应原HEAD与SSS增量，保留原始记录。
工作分支随后快进到玻璃提交 `cea67aed2f8a4d7f51fab25f9d436b86a5df4ff9`，
SSS增量通过三方同步保留；本轮只复核SSS源码、编译、文档和差异，未重跑GPU。
本页涉及SSS的WGSL哈希与捕获时源码清单一致。Snapshot的Solid specialization
继续接纳Solid/SSS两个prepared profile，完整Definition文档更新为包含subsurface的七键。

未用参考原型清理：源码、测试与文档搜索没有找到旧compare_jobs.py的有效调用，
其Cycles0.02门未用于本页实际验收。原件及SHA256归档到本任务生成物目录
`unused-reference-helper/`，正式fixtures中移除该文件，未运行原型checker。
固定捕获入口继续使用compare_captures.py的原0.012／0.015门，不维护第二个数值判据。
