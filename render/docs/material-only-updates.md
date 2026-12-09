# 已提交静态资源的材质局部更新

`StaticSceneRenderer::begin_streamed_materials` 更新已有材质槽，保留已提交 geometry、draw、skin、
lights、lines 与 bounds。它是可删除的渲染派生状态，不读 Project、文件或 Widget，不产生作者
Revision、Command 或 Undo。前端当前仍走完整模型准备入口；本 API 完成不表示前端已接入或
Native 窗口已验收。

## 身份与来源

完整更新成功后，`prepared_material_owner()` 给出不可构造、不可序列化的
`PreparedMaterialOwner`，只含 renderer-local Weak 标记与已提交 generation。
`prepared_material_slot(owner, current_source_version)` 选择已有 Asset 槽；缺失或多个槽同时
指向该版本时明确拒绝。ModelDefault 和 BuiltinGeneratedNeutral 不可通过此入口变成作者材质。

`MaterialReplacement` 包含不透明槽、新 exact `ResourceVersion` 和绑定策略。新来源须属于同一
Asset；新正文通过调用方 `SceneRenderSource::material` 读取。draw 保留其原逻辑槽键，
`material_slot_source` 报告该槽当前已接受的来源版本，避免将新作者版本描述为旧槽版本。
任何成功的完整或材质提交（包括 GPU 内容相同的来源版本变更）都会推进 checked generation，
使旧 owner/slot 失效；获取新 token 后才可继续。token 不持 GPU 资源，也不是权限证明。

调用方必须提供当前已授权、不可变的封闭来源，并在异步安装前后验证自己的 Project/Session、
完整基线与租约。renderer 不验证 Project 权限；同 ResourceVersion 内容不可变仍是
`SceneRenderSource` 的合同。不得以已有 GPU 对象、token 或版本数字代替当前授权。

## 绑定策略

- `Retain`：显式继承已提交封闭纹理。完整有序绑定元数据（ID、usage、AssetRef 的 pin 表达、
  色彩空间、通道、UV、transform、sampler）、解析后的七槽版本和 demand 均须相等。
  只重新读取/校验新材质和解析引用，不读取 Model、纹理 descriptor、decoded mips 或 payload，
  不做 model/primitive/pixel fingerprint。scalar、alpha、double-sided 可变化。
- `Resolve`：引用、采样器或坐标改变时使用此策略。UV 资格来自完整提交时收集的每槽最低 UV
  容量，包括零尺度 draw；不重新扫描 Model/geometry。新纹理须有合法 RGBA8 descriptor 与
  指纹相符的 sealed `VerifiedTextureMips`，不做同步 decode fallback。未改变的版本复用已提交
  闭包元数据；若调用方不能保证该闭包当前仍合法，应走完整来源更新。

IOR/specular、标量清漆及两种specular贴图沿同一 `CpuMaterial` 和绑定准备路径处理，
局部更新不另建材质算法。透射的具体执行能力由当前视图档案决定，作品参数和来源不在
这里被改写。纹理精度与完整来源校验继续遵守原合同。

## 统一提交与预算

候选使用原 `PreparedUpdate` 的显式 RetainCommitted mode，并沿原 `PendingUpdate`、
`UploadScheduler`、allocation transaction、consumer reservations、FramePins 和 streamed
finish 路径。资源准备/提交不复制或遍历已提交 draw/geometry/skin 集合。

多个槽先完整验证、预算准入；新纹理全部 fence-ready 后，才构造完整材质候选并原子替换。
拒绝保留完整旧帧。FrameResourceBudget 暂时不足时保留 pending；整个 frame allowance
不足时沿原终止错误取消 pending。StaticSceneLimits 和设备/消费者/上传预算不提高。

geometry consumer leases 保留在 renderer；纹理与采样器 leases 归各材质依赖。被替换槽退租，
其他槽与在途 FramePins 继续保活；重复物理键仍按原 consumer 去重。纹理目录以每槽版本使用
计数增减，未引用版本退出目录，原共享池保留/驱逐规则不变。

空更新是零变化，保留原 pending。非空候选等于已提交状态时取消更旧的材质 pending，
不推进 committed generation、不上传；有 pending 完整 Scene 更新时拒绝局部覆盖。
来源版本变化但 GPU key 相同仍完成一次 metadata commit，上传为零且旧 token 退役。

## 计数与验证边界

`StaticPreparationStats` 保留原七项，并增加 full draw 检查、材质局部调用/槽数量、纹理
metadata validation/fingerprint 和实际 small material key 输入字节计数。它们是累积准备工作，
包含失败候选已完成的检查；不是 GPU 时间、texel fetch 或 RSS。

当前材料key的输入域为 `cell.material.bind.v3`，固定字节数1356：21字节域标识、
432字节GPU uniform、七个texture key和七个sampler key各64字节，以及七个需求/显示标志。
前版为908字节，增加448字节，其中uniform增加192字节、四个新增key增加256字节。
这个精确计数进入现有准备预算和统计，不使用“小于1KiB”替代实际布局。

原 `StaticSceneView` 每次绘制仍按 draw 选 alpha/double-sided pipeline、构建实例与排序透明
对象；本 API 不承诺整帧零 draw 遍历。资源准备/提交阶段不做几何扫描。

### Mask 的颜色与深度覆盖

`Material.mask` 从现有 `AlphaMode::Mask` 派生，保持不透明批次顺序与深度写入；
它不进入作者格式，也不把 Mask 当作需要中心排序的 Blend。主颜色管线使用独立位128与
`fs_mask`，Opaque/Blend 保持原颜色入口，阴影与选择轮廓保持各自的截断入口。

Mask 在完成原着色与导数采样后，仍按原 `alpha < cutoff` 判定：保留片元输出原颜色和
`input.position.z`；被裁片元输出预乘 RGBA0 与深度1。该路径依赖当前正向深度、
Depth32Float、LessEqual、clear1、单采样且无 stencil 写入/occlusion query：已有深度小于1时
被裁片元不能写入，已有深度等于1时颜色与深度均保持。它不增加 pass、attachment 或 bind group。
更改这些深度/采样约定时必须重新评估；显式写深度可能影响 early-Z，不承诺性能提升。

此实现修复了原2×2 alpha棋盘、cutoff .6在完整PBR预览中主体消失的问题；尚未把具体驱动或
编译器确定为根因。原素材、UV和门限不因修复改变。实际像素回归位于
`frontend/asset_preview/src/material_preview/draft_gpu_tests.rs` 的
`gpu_original_cutout_mask_retains_visible_opaque_texels`；发布平台和运行结果见
[基础版收尾验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/pathtrace-closeout-2026-10-12/README.md)。

CPU 合同位于 `scene::material_updates::tests`；实际设备门禁位于
`tests/streamed_static/material_updates.rs`，通过 `streamed_static_gpu` 登记。Native 精确执行：

```sh
cargo test --locked -p render --test streamed_static_gpu \
  material_updates::material_only_scalar_100_texture_atomicity_and_owner_native \
  -- --ignored --exact --nocapture --test-threads=1
```

该门禁以同一 renderer 的 100 次更新核对准备计数、GPU/consumer 复用、跨 renderer 和退役
身份拒绝、两个槽整批拒绝、纹理 pending 旧图/完成切换、source-only 零上传、alpha/DS 与恢复
画面。GPU 回读使用 64² RGBA8 sRGB，不能称线性辐射 oracle。旧共享与 skin/inflight 门禁也应
按资源所有权改动定向执行。wasm 编译、浏览器 GPU、实际窗口与前端调用方接入分别报告。
