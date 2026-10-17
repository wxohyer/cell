# 完整 Material Draft 预览

`MaterialPreviewSource::Draft` 显式持有真实 `AuthorMaterialAnchor` 与
`MaterialDraftDependencies`。它不创建 Saved Material root，不改作者正文、History 或 Revision。
原 Saved DTO 和 Author proof 路径仍保留；只读 facade 使用 project、project_revision、material_asset、
baseline_metadata、snapshot_resources。只有 Saved/Author 的 snapshot_resources 返回 Some。

`AuthorParameters(Arc<AuthorMaterialAnchor>)` 是完整闭包等待期间的独立作者根显示来源，
不是 Draft 或 Saved。它不提供资源 Snapshot、纹理 resolve、mips 或项目数据块；Studio 从
真实根的基础 PBR 参数构造私有 display slot，保留 Alpha／double-sided，使用中性扩展。
原 Author metadata 和所有纹理绑定均保持不变，状态明确为“作者基础参数 · 贴图准备中”。
完整 Author 到达后，来源切换重建完整材质 slot，但复用同一球体几何；不能因为 metadata Arc
相同就漏装纹理。完整 scalar／definition overlay 不能借该根显示来源冒充闭包资格。
Host 在安装根显示前验证真实 Anchor、当前根 key 和 view lease，Busy 通过任务唤醒或有界
退避恢复，不持续请求前台空帧。权限、根或 lease 退休仍使来源不可用并撤掉旧像素，不能回落
到 Saved。隐藏文档的不可用图片也在 encode 清理阶段注销，Host 需继续执行该清理阶段。

## 候选与资格

`MaterialDefinitionInspector::definition_preview_candidate` 返回有界 owned typed DTO：完整 definition、
Begin baseline、可选原 Author SourceKey、options generation、candidate generation 与显示种类。
Submitted 使用原 request 的 baseline/options，不借当前 Frame 悄悄重设并发前提。
原 scalar getter 仍可用于既有调用者；完整显示必须选择新资格管道。

`QualifiedMaterialDraft::new(anchor, dependencies, candidate, baseline_author)` 核实：

- 原 baseline 的 Project／PR／cursor／asset／author revision／fingerprint／saved／dirty 与真实 AnchorKey 相同。
  fingerprint 指原已确认作者根，不是新 Draft definition 的 hash。
- dependencies 属于同一个 Anchor whole owner，候选精确 refs 集合与封闭依赖完全相同。
- 通过 Backend `validate_against_material` 共享保留 ID／用途／顺序和作者合法值规则。
- Begin SourceKey=Some 时，必须提供原完整 Author proof，key 与 root key 匹配；None 时不得补入后来到达的 proof。
- base、extensions、Mask cutoff、UV transform 的 f64→f32 不得溢出或非零下溢到0；不夹取作者值。

输出 overlay 保存 Weak owner、原 lease 与完整 typed candidate。`existing_id=None` 仅在私有 display
metadata 生成临时 slot ID，不回填 DTO／Command。无 author JSON 重编码或每帧 Model/pixel hash。
Host 仍负责真实权限更新、原 Session／RootSemanticRef、options/候选/projection generation、迟到任务过滤。
资格就绪不等于 GPU 已接受或画面已渲染。

## 稳定来源与 Renderer D

同 refs 的 metadata 修改复用 Anchor/Dependencies Arc；完整 metadata 在独立 overlay 中变化。
这样 source owner 不会随每次数字 Update 改变，避免反复注销旧图。
Studio 保留几何／Model owner和已封闭 mips。材质 metadata 每次确实变化使用新的私有 display version，
它不进入 Project IO；完整准备的 projection 精确引用该版本，不把旧 explicit pin 解析到新版本。

首次 source／shape／Model／ground／device 变化走 full prepare。成功后保存 renderer 的 opaque
PreparedMaterialOwner/Slot；同 owner/geometry 的 metadata 更新调用 `begin_streamed_materials`：

- 完整 bindings 相同用 Retain，更新 base uniform、Alpha、double-sided。
- sampler／UV／transform 等 bindings 变化用 Resolve，即使 refs 集合没变；已封闭的未变纹理 key 仍可复用。
- 每次成功 full/material commit 后重新取得 owner/slot，旧 generation 不复用。
- pending 完整候选不冒充已经显示；状态说明当前画面尚未切换。错误撤掉派生画面，不显示混合 texels。

只承诺资源准备／提交的材质路径不遍历 Model/draw/geometry；整帧正常绘制和透明排序仍存在。
新依赖 source owner 首次提交及 Cancel 切回另一个 source 可以是明确的 cold full prepare。

## 当前 Raster 能力

完整候选可表达七个合法纹理角色，但 Static renderer 非默认 IOR/specular 与扩展角色仍明确
Unsupported，作者值和合法 Command 均保留。没有新增 shader 或将扩展静默归零。
纹理规范像素资格也不自动代表某个 renderer 支持其格式。

## 已验证与尚需 Host 验收

CPU 覆盖新真实 Project-backed Texture 依赖、whole owner/key/lease、七角色临时 slot、f64拒绝不夹取、
精确 display pin、原 Saved/Author 与完整表单回归。wasm 检查通过。

Apple M4 Metal 192²实际小图覆盖：新2×2纹理、UV/sampler、Mask/Blend、从球体内部观察双面效果、
Cancel恢复Author、非默认IOR明确Unsupported。100次scalar后material-only counter增加100，
full preparation/draw、Model校验、geometry与texture fingerprint计数不增加。验证作用域无GPU错误。

这些是源码／CPU／独立GPU证据，不代表 App wrapper/当前UI安装、实际鼠标交互、保存重开或Web浏览器
已经验收。Root Host 完整 Draft 读取、权限／迟到结果和UI接线仍要独立完成。
