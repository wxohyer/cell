# Cell 3D 与 3D Tools 分阶段迁移和验收

日期：2026-09-08。状态：**待评审的实施计划；本次仅完成设计与源码审计**。
源码基线 `main@6c1f17a`，工具链 Rust 1.90.0，锁定 wgpu 29.0.4。
设计入口：[资源/场景/运行](../architecture/three-d-asset-system.md)、
[渲染/材质/高斯](../architecture/three-d-rendering-system.md)。
当前能力与缺口见[源码审计](../history/three-d-system-audit-2026-09-08.md)。

## 1. 范围与不可混入的迁移

本计划建立 `three_d` / `cell_3d` 与 `three_d_tools` / `cell_3d_tools`，
把已存在的 Scene/Prefab 内核、CPU 三维数据与来源转换放到明确位置，
再将 render 的三维原型接入正式资源和流水线。保留项目资产目录、AssetId、事务与历史。
这不是重新实现 DB、EUI、Blueprint 语言，也不替换整个 `.cell` 工程格式。

D0 不改 `.scene/.prefab` schema、不增加新行为、不顺带修复所有旧原型；
后续格式/行为迁移各有独立 fixture 和回退点。已确认的旧数据不因新导入失败而丢失。
根 README 只登记实际建成的 crate；实施前不把设计中的目录列为现有模块。
跨 crate 新边在实际加入时同时更新架构理由、依赖检查与生成图。

| 当前所有者 | 拟迁移目标 | 保留/适配 |
| --- | --- | --- |
| scene_editor Scene/Prefab 文档、typed ID、纯校验 | cell_3d::document | 项目 Adapter/语义 Action/历史留 scene_editor；旧公开类型路径过渡 re-export |
| math Mesh3d/material/texture 混合结构 | cell_3d mesh/material/texture | 几何数学留 math；固定内联布局先有兼容转换，不长期保留两套权威 |
| math OBJ/glTF IO | cell_3d_tools import/export | 删除无正式使用方的旧 I/O 前保存现有样例与等价性检查 |
| animation skeletal/3D clip | cell_3d rig/animation | Key/Easing/Transition 等 EUI 使用的通用部分不迁；不反向 re-export |
| animation glTF IO / Playground from_gltf | cell_3d_tools import::gltf | runtime/render 只消费规范资源；Host 提供 bytes/resolver |
| render playground GPU 代码 | render::three_d | GPU buffer/shader/pipeline 留 render；Arena 留样例与相机输入组合 |
| db/project bytes 导入和提交 | 原模块增加通用多 Blob/资源图准备能力 | 禁止 db/project 依赖 cell_3d 或具体格式 SDK |

## 2. 里程碑与退出条件

所有 D 批次当前均为未实施；编号表示依赖和评审边界，不代表已承诺的日期或固定工期。
一批可拆为多个小提交，每个提交必须可解释、可回退，并同步 README/验证证据。

### D0：建立边界，原文件可重开

- 建立 cell_3d 纯数据入口和 tools 最小边界，先迁 Scene/Prefab/ID；Prefab 错误改纯领域类型，
  在 Adapter 转译。检查没有 render/UI/project 反向进入数据内核。
- 记录 math 与 animation 迁移清单；按消费者分别移动和修正导入路径，避免模块间循环。
  tools 不默认启用 native SDK；不为目录完整性创建大量空包。
- 保持 schema/domain key/ID 前缀/序列化和旧 re-export；新的组件字段和多 Blob 留 D1 之后。
- 退出：旧 `.scene/.prefab` golden bytes、完整引用、复制、Undo/Redo、保存重开通过；
  受影响包、调用方和 wasm 检查通过。无 GPU 行为变更，不以本批编译宣称三维画面已完成。

### D1：规范格式与大资源原子发布

- 固定 Model/Material/Texture envelope、typed Blob、坐标/单位、stable local ID、SourceMap
  和 ImportReport；为子资源身份/删除/未知字段建立兼容 fixture。
- 补通用 staging/seal、不可篡改的一次性 prepared graph、多 Blob Revision、
  依赖闭包/来源记录/Head 原子发布；不把百 MB 内容复制进每份 WorkingCopy/Undo。
- 明确 retention 根、取消与恢复、cook key、CPU/GPU 分层状态和预算。实际删除 GC 不夹带上线。
- 做小范围 ufbx 样例评估和坐标/动画对照，以证据决定 D5 的 FBX 后端；不是默认引入 SDK。
- 退出：缺 Blob、摘要不符、过期 Revision、权限拒绝、取消、提交中断均不改变旧成功资源图；
  重开后全部 Blob 可达。测工作集与复制量；报告尚未完成的 native/Web worker 能力。

### D2：静态来源到可编辑 Scene 的最小闭环

- glTF/GLB bytes + resolver → 规范数据 → 原子导入 → Model/Material/Texture → Prefab/Scene。
  首次导入立即记录来源身份和 import baseline；不等 D5 才补。
- 支持 static profile 的节点层级/实例、三角面、材质槽、UV/颜色/采样器等；skin/morph/动画
  此时默认明确拒绝，只有显式固定姿态导入才可烘焙并报告损失。
- 实现当前单根、非嵌套 Prefab resolver 和继承树投影；场景文件只保存引用与覆盖。
- Playground 先改为消费规范资源，随后接 Scene Viewport；材料缺口仍按 D3 状态显示。
- 退出：导入、拖入场景、多个实例、改 Transform/材质绑定、保存重开、资源删除保护可操作。
  同一 mesh 的 1000 实例共享几何/纹理；变换不重传几何。Mac 运行和 Web 实际首帧分别验收。

### D3：正式图与正确的基础画面

- Render Graph 资源版本、读写依赖、初始化/usage/格式校验、剔除和池复用；
  管线配置解析、能力降级、诊断；保留 basic forward，建立 Forward+ 的数据与插入接口。
- Correct PBR/Unlit/MatCap、Opaque/Mask/Blend 队列、UV/normal/AO/emissive/mip、
  HDR/IBL/方向光阴影/统一显示变换。MatCap 增加材质入口和不改资产的视口预览入口。
- 多 camera/view history 所有权、拾取、Gizmo、EUI encode 合成；设备丢失和 resize 路径。
- 退出：图错误 fixture 拒绝、1000 实例共享性成立、固定 PBR/MatCap 参照场景像素和交互验收，
  编辑器图标/文字不受曝光影响；实际 pass、内存/上传量、CPU/GPU 计时口径可检查。

### D4：完整动画语义与实例运行

- 完整非 joint 祖先、多个 skin binding、rest/inverse-bind/pose 分离；
  STEP/LINEAR/CUBICSPLINE、morph 与权重动画、loop/clamp 终点。
- 共享资源 + 每实例时间/Pose/scratch，导入影响数裁减与重采样带误差报告；
  crossfade/root motion/动画事件按可测契约逐项加入。
- 退出：两实例不同 clip/time 互不干扰；父节点动画、负/非均匀缩放、非循环终点、
  缺省 inverse-bind 和合法/非法输入的 fixture 通过；Mac/Web 蒙皮实际像素比较。

### D5：重导入与多来源

- 三方比较上次 import baseline、Cell 覆盖与新候选图；稳定 ID、字段所有权、
  子资源删除/重命名/歧义、原子切换与失败恢复。
- FBX 正式档案 → Blender 固定版本 Bridge → Unity/UE Editor Bridge 逐个交付，
  每个来源都必须经过同一候选图。Unity 动画/Morph 不默认交给 glTFast。
- 固定 host/插件版本、source-project namespace、工具参数、依赖 hash 和损失报告。
- 退出：来源改几何后 Cell 材质覆盖和场景布局保留，已删除 Mesh 不换绑到另一个对象；
  三维语义与源工具样例对照通过才发布该档案支持声明。脚本/引擎行为不计作默认支持。

### D6：Blueprint 驱动 Play/Stop

- 通用 HostCall/typed external ref、节点定义/编译扩展先进入各自所有者，
  场景操作在 bridge 注册；BlueprintBehaviour 作为单独 schema 增量。
- 一致资源快照启动 SceneInstance；run/instance/generation 隔离，Stop 取消未完成任务。
- 退出：移动/显隐/生成销毁/动画控制、失效句柄与晚到异步结果正确；
  Stop 不污染作者文档；显式 Apply Runtime Changes 经 Diff、Revision、事务与 Undo。

### D7：高斯泼溅首个可交付档案

- GaussianAsset schema/注册、固定 PLY/glTF 扩展 importer、分块/LOD/预算、独立实例组件。
- 可见性/投影/排序/渲染、捕获颜色域、opaque mesh 遮挡、拾取/代理；
  明确透明交叉、正交相机和负缩放等未验证范围。
- 退出：固定 10 万和 100 万规模样例记录全量显存/工作集、排序、overdraw 与 P95 帧时，
  不要求所有档案在所有设备同帧率。裁切、加载/卸载、旋转视角、保存重开和设备恢复可操作。
  不只创建 GaussianAsset 空结构就宣布支持。

### D8 / D9：按实测增量扩展

先验证 Forward+ 灯光规模，再逐项加入 clearcoat/sheen/transmission、TAA/AO/SSR、
纹理压缩、LOD/场景分块/streaming，效果依赖和降级进入配置编译器。
后续 GI、lightmap/probe、材质图、terrain/VFX、physics/audio、USD、光追/路径追踪
各立独立里程碑和样例；不借“现代化”一次性绑定全套第三方中间件。

## 3. 依赖顺序与并行边界

`D0 → D1 → D2` 是首条主线；D3/D4 可在 D2 后按文件所有权并行。
D5 重导入依赖 D1/D2，来源动画依赖 D4；D6 变换控制可在 D2 后提前，动画节点依赖 D4。
D7 依赖 D1/D3，无须等 Unity/UE 桥全部完成。D8/D9 以实际性能或产品场景触发。

优先推荐开始的代码批次是 D0 的 Scene/Prefab/ID 纯内核抽取，随后 D1 多 Blob 原子提交。
如果需要很快看到画面，可在独立 Arena 上验证 D3 材质公式，但它不能替代正式资源闭环，
也不能让正式模块反向依赖 Arena。

## 4. 验证矩阵与证据口径

| 类别 | 必须保留的证据 |
| --- | --- |
| 格式/身份 | golden bytes、版本迁移、stable local ID、完整依赖、非法/极限数据拒绝 |
| 事务/恢复 | 权限、过期 Revision、故障注入、取消、Undo/Redo、保存重开、多 Blob 可达性 |
| 来源语义 | 固定导出器版本和选项、source/canonical 统计、变换/蒙皮采样误差、损失报告 |
| Render Graph | 未初始化读取、环、usage/format/sample冲突、无用 pass、history 与 in-flight 生命周期 |
| 画面 | 固定相机/光照/曝光/viewport 的 PBR/MatCap/透明/动画/高斯参照图；说明容差和差异 |
| 交互 | 导入到放置/编辑/保存/重开、Prefab 继承、拾取、Play/Stop、多视口与资源重新加载 |
| 性能 | 硬件/后端/分辨率，冷/热加载，CPU/GPU时长，P50/P95，驻留/峰值/每帧上传和 scratch |
| 平台 | Mac native、浏览器 WebGPU、Windows 各自运行证据；wasm编译不等于Web画面，WebGL2另列 |

基准样例至少包含：材质球网格；多UV/独立AO与MR/Mask与Blend；多实例与负缩放；
带非关节祖先、多skin、多clip、morph、8影响数的角色；缺依赖/损坏来源；
重导入时对象重命名/删除/增加且保留 Cell 覆盖；高斯与不透明几何的混合场景。
不使用单个“好看的示例模型”代替上述边界检查。

执行 Rust 变更前按[验证矩阵](validation-matrix.md)检查 LFS/环境与锁定依赖；
运行 fmt、受影响包测试和调用方检查，共享变更新增 wasm 检查，GUI 变更实际运行。
只有出现新修改、失败或未解决风险才扩大/重复检查。此文不把未来命令结果预填成通过。

本次设计文档的完成门禁仅为源码证据复核、相对链接、`check_docs` 与 `diff --check`。
本次未进行 Rust 构建、GUI/视觉或 3D 性能验收；这些由各 D 批次产生。

## 5. 主要风险与退出策略

| 风险 | 提前控制 |
| --- | --- |
| 重新建立另一套资源/场景权威 | 无格式变化抽取 + 旧路径适配；禁止并行Catalog和第二套历史 |
| 大文件内存放大或提交后Blob丢失 | staging handle、多Blob归属、故障恢复和峰值内存门禁先于大量导入 |
| 来源重导入换绑/覆盖手工编辑 | 首导SourceMap、三方比较、歧义拒绝、删除ID不复用 |
| “字段有了”却没有正确效果 | 来源/材质/动画逐项fixture和像素证据，支持声明按档案发布 |
| 图配置任意组合导致非法/高开销帧 | 类型化声明、能力解析、预算、last-known-good配置和诊断 |
| Web被原生SDK或同步重型任务拖住 | 纯库/native worker边界、显式Worker或分片、平台实际首帧与输入响应 |
| 高斯与mesh混合出现颜色/透明错误 | 捕获颜色独立分支、受限混合档案和可见限制，后续再提高合成准确性 |
| 一次抽取过大难回退 | 先D0小提交，再格式/事务/renderer分批；保留旧成功资产和可读旧Revision |
