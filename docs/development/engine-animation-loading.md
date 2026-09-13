# 内燃机动画与加载性能调查

## 范围和计量边界

输入为 `Petrol_Engine_Reference_V3_PBR_Clips.glb`（43,134,916 字节）及
`Petrol_Engine_Reference_V3_PBR.blend`（50,628,647 字节），并只读检查已经导入的
`Petrol_Engine.cell`。源文件和项目内容均不因本次修复改变，无需重新导入。

## 跳帧发生在旋转采样阶段

逐通道比对原 GLB 和五段已导入动画：每段 222 通道，插值类型、数组长度和关键帧数量一致，
全部时间/数值分量的最大差异为 `8.88e-16`（JSON 浮点往返）。没有导入丢帧。

`Cycle_720` 的 `MECH_Crankshaft` 在 `1.966666698 → 2.0s` 两个键之间四元数点积为
`-0.9996573`。四元数 q 与 -q 表示相同方向，旧代码却把旋转当成四个普通数线性混合，再归一化，
因此经过错误的长弧。在 Scene 第 119 个固定 1/60 秒采样点 `1.9833333333s`：

| 结果 | 曲轴角度 |
| --- | --- |
| 原错误插值 | +1.4916° |
| 正确最短路径插值 | -178.5000° |
| 两者实际方向差异 | 179.9916° |

同类符号转换还在曲轴 `5.9667 → 6.0s`、排气凸轮 `3.0 → 3.0333s`、
进气凸轮 `4.9667 → 5.0s` 出现。Model 与 Scene 共用底层采样；Model 的真实 dt 不一定
踩中很窄的错误峰，因此肉眼不容易复现；Scene 的固定步长会稳定命中。

修复遵循 [glTF 四元数插值规范 C.4/C.5](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#interpolation-slerp)：
LINEAR 旋转采用最短路径 SLERP，小角度使用稳定的归一化近似；STEP、CUBICSPLINE 保留作者原始
插值和切线语义。源关键帧不改写。Scene 播放时间改在输入帧按实际 dt 推进，GPU 编码不再偷偷
推进固定 1/60 秒；暂停和非活动视图不推进，单次异常大 dt 与 Model 同样限制到 0.25 秒。

回归覆盖等价 q/-q、恒角速度、真实边界、STEP/CUBIC、Scene/Model 姿态一致及作者状态不变，
并检查 30/60/120 Hz 与不均匀帧间隔下的 Scene 文档时钟。

## 加载成本与修复

该模型有 264 Primitive、267 节点、1,069 个几何 Blob 角色（293 个唯一几何 Blob）。
全部模型/贴图约 462.56 MiB，其中 32 张 RGBA8 贴图为 452 MiB；与 41.14 MiB 的压缩 GLB
不是相同 I/O 体量。完整 PBR 就绪必须包含这些贴图，不能仅用导入操作返回或未贴图首画面作对比。

定位并修复：

- Loader 原来在每个 Blob 校验时重建整份 Model 元数据校验，主 Model 约 1,071 次；
  GPU 准备又按 264 个 Primitive 各验证一遍。
- 新增不可变的 `ValidatedAssetDocument` / `ValidatedModelAsset` 借用，分别在读取批次和
  同模型解码批次复用验证；元数据检查降至两次和一次。
- guard 建立 Blob role 到全部使用者的索引，避免每块都扫描全部 Primitive。跨 Primitive、
  多 stream、多 chunk 的全部 typed 用途依旧校验；摘要、长度、预算、非法值和完整身份检查不减少。
- sha2 0.10 的 aarch64 硬件路径需要显式 feature。仅为该架构启用运行时探测的 `asm` 后端，
  不支持的 CPU 仍用软件实现；SHA-256 与持久 BlobId 不变。锁文件只新增所需 `sha2-asm 0.6.4`，
  未升级已有依赖或工具链。

## Blender 实测

本机 Blender 5.2.0 LTS，以独立 background / factory-startup / disable-autoexec 进程执行；
首次加三次重复，每轮新空场景，不修改源文件。操作时间不含进程启动，不含 GPU 首帧，
OS 缓存未清空，不能称为冷磁盘测试。

| 操作 | 首轮 | 三次重复中位 |
| --- | --- | --- |
| 打开 `.blend` API | 0.827 s | 0.787 s |
| 导入 GLB API | 1.366 s | 1.416 s |
| `.blend` 加载及全部图片 CPU 就绪 | 2.155 s | 2.088 s |
| GLB 加载及全部图片 CPU 就绪 | 2.543 s | 2.992 s |

每次打开/导入返回时 `Image.has_data` 均为 false；强制访问图片像素又耗时 1.18–1.58 秒。
该隔离测试没有复现 0.1 秒完整导入，但不代表用户对交互响应的观察错误；懒加载、缓存、
几何先显示与 GPU 准备需要分别衡量。

## Cell 复验入口

```bash
cargo test --locked -p cell_3d -p db
cargo test --locked -p cell_editor --lib scene_document_clock
CELL_MODEL_PREVIEW_PROJECT_PATH='/path/to/Petrol_Engine.cell' \
  cargo test --locked -p cell_editor --lib model_open_stage_timings -- --ignored --nocapture
CELL_BENCH_MODEL='/path/to/resource-0049.cellmodel' CELL_BENCH_OBJECTS='/path/to/.cell/objects' \
  cargo test --locked -p cell_3d --test validated_decode_bench -- --ignored --nocapture
```

完整加载基准在同一项目上重复三轮，单列资源读取/校验、CPU 首帧编码、提交并等待 GPU 完成，
视口固定 800×600；设备/Workbench 启动不计入模型打开。稳态帧另列，不冒充重新打开耗时。
提交等待包含 GPU 和驱动等待，不是硬件 timestamp 得到的纯 GPU 时间。

### 同条件前后对照

暂停旧编辑器动画、无并行编译后，在同机、同一开发构建配置、同一完整模型数据上测三轮。
未清空 OS 文件缓存；“完整首帧”是每轮资源读取/校验 + 首帧 CPU 编码 + 提交等待的合计，再取中位。
它不等于文件选择器点击响应，也不与 Blender 的 CPU-only 操作返回时刻直接画等号。

| 阶段（三轮中位） | 修复前 | 修复后 |
| --- | --- | --- |
| 资源读取与校验 | 9,985.63 ms | 1,825.05 ms |
| 首帧 CPU 准备/编码 | 3,850.72 ms | 1,425.29 ms |
| 完整 PBR 首帧完成 | 14,021.07 ms | 3,462.43 ms |

完整首帧约提速 4.05 倍（减少约 75.3%）；没有声称达到 0.1 秒瞬开。
三轮 GPU 资源统计相同：纹理 473,956,352 字节、几何 35,766,248 字节，未靠降低贴图质量或少画模型换取速度。
另尝试的单 crate 开发优化配置未带来稳定额外收益，已撤回，未将其保留为产品改动。

### 验证结果

- `cell_3d` / `db` 全部测试合计 162 passed、1 ignored，含 SHA-256 长消息已知向量、非法元数据、
  跨 Primitive 共用 Blob、多个 span、摘要及预算拒绝。
- Scene 文档时钟回归通过，30/60/120 Hz 和不均匀帧间隔得到同样经过时间，暂停/非活动不推进。
- 原始 GLB 与导入动画逐通道比对及关键边界 Scene/Model 投影回归通过。
- 已启动新原生程序打开 `Petrol_Engine.cell/Main.scene`，播放 `Cycle_720`；GUI 操作不改作品数据。
- 材质/静态场景 GPU 回归分别 9 / 14 passed，原生构建及 wasm32 编译通过；Web 未作浏览器视觉验收。

本机原始证据：`/tmp/engine-animation-audit.json`、`/tmp/engine-blender-timing/`、
`/tmp/engine-open-*.txt`、`/tmp/engine-*-sample.txt`。前后对照保留了同一基准的旧/新可执行文件；
有编译竞争的诊断样本不用于最终对照结论。
