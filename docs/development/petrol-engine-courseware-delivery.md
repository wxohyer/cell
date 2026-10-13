# Petrol_Engine 四冲程课件交付检查

## 工程与来源

- 工作区内的交付工程：`exports/engine-courseware-acceptance/projects/Petrol_Engine.cell`
- 场景：`Main.scene`，包含一台名为“内燃机｜四冲程｜720°”的 Prefab 实例及绑定的 Animator。
- 来源：`Petrol_Engine_Reference_V3_PBR_Clips.glb`；交付副本位于 `exports/engine-courseware-acceptance/sources/`，SHA-256 见 `evidence/petrol-engine/project-checks.json`。
- 可携带归档：`exports/engine-courseware-acceptance/deliverables/Petrol_Engine_courseware.tar.gz`（约 227 MB），SHA-256 为 `8942d6e7aeb56a02a7c00a277816f84fbf5a8ab79969b8e0a4abc016d02c6d32`。归档已核对含项目、原 GLB 和验收记录，排除运行期 `session.lock`。
- 动画：`Cycle_720`（8 秒完整周期），`Intake`、`Compression`、`Power`、`Exhaust`（各 2 秒）。Scene 工具栏默认选择完整周期；“片段”按钮按上述次序切换，切换后点击“播放动画”。

当前编辑器行为（2026-10-13）：Scene 工具栏的片段列表统一按名称、稳定版本身份排序。
上面关于默认完整周期和四冲程次序的描述是旧交付构建的记录；当前编辑器不会根据
`Cycle_720` 或阶段名称赋予优先级。需要教学顺序时，由项目 Blueprint 显式选择动画与定位。

可在一个新的输出目录复建，不覆盖已有 `.cell` 工程：

```bash
cargo run --locked -p cell_editor --features three-d-acceptance --bin cell_3d_acceptance -- petrol-engine <输出目录> '/Volumes/App/Models/petrol engine/Petrol_Engine_Reference_V3_PBR_Clips.glb'
```

## 验收边界

| 检查 | 结果 | 证据 |
| --- | --- | --- |
| 真实 GLB 导入、五段动画与 Animator 绑定 | 通过 | 正式 Project Command 生成器；`evidence/petrol-engine/project-checks.json` |
| `Cycle_720` 姿态变化、保存和关闭重开 | 通过 | 生成器读取 Scene 快照并比较节点姿态，重开后再次加载 |
| 原生编辑器显示发动机、播放、暂停、片段切换 | 已观察 | 2026-09-13 在独立标识的 Cell Editor 构建中打开 `Main.scene`，播放时活塞/曲轴姿态可见变化；暂停保持当前帧；五段片段可切换并回到完整周期。画面材质、构图仍需课件作者目视确认 |
| 独立 Metal 像素回读、浏览器 WebGPU 播放 | 待验 | 当前原生 UI 观察不能替代这两项 |

工程及原 GLB 均为较大文件，放在 Git 忽略的 `exports/`，代码提交只包含可复建的生成器、Scene 播放修复和本文档。交付归档已经包含工程、来源副本与 `evidence/petrol-engine/`；不要只提交截图或单独的 `.glb`。
