# 完整材质草稿预览

`QualifiedMaterialDraft` 将完整材质候选与真实作者根、封闭纹理依赖关联，
供 `MaterialPreview` 在私有展示台中显示；它不创建 Saved root，不修改作品、历史或修订。
源码：[候选资格](../src/material_draft_overlay.rs)、[来源](../src/material_data.rs)、[展示台](../src/material_preview.rs)。

## 来源与职责

| 类型 | 职责 |
| --- | --- |
| `MaterialPreviewSource` | 明确区分 Saved、AuthorParameters、完整 Author、Draft 与 Unavailable |
| `MaterialDefinitionPreviewCandidate` | 保存完整 definition、原 Begin baseline/source key、选项与候选代际 |
| `QualifiedMaterialDraft` | 核对候选与真实 Anchor/依赖，产生仅供渲染的 overlay |
| `MaterialPreview` | 维护独立几何、私有材质槽、显示来源和 GPU 准备状态 |

AuthorParameters 只显示真实作者根的基础参数，保留 Alpha/双面并使用中性扩展；
不提供资源 snapshot、纹理解析或 mips，状态标明“作者基础参数 · 贴图准备中”。
完整 Author 到达后安装纹理且复用几何；不得因 metadata Arc 相同跳过来源切换。
权限、根或租约退休时撤掉旧像素，不能回落到 Saved。隐藏文档也必须执行图片清理。

## 草稿资格

`definition_preview_candidate` 返回有界 typed DTO；Submitted 仍保留原 request 的基线与选项代际。
`QualifiedMaterialDraft::new` 核对以下条件：

- 项目/版本/cursor/资产/作者修订/指纹/saved/dirty 与真实 AnchorKey 一致；指纹属于原作者根。
- 依赖属于同一完整 owner，精确引用集合封闭且相同；共享领域校验保持 ID、用途和顺序。
- Begin 有 SourceKey 时必须提供原完整 Author proof；没有时不能补用后来到达的 proof。
- base、extensions、Mask cutoff、UV 变换的 f64→f32 无溢出或非零下溢，不夹取作者值。

Host 仍负责原会话、RootSemanticRef、权限、租约、选项/候选代际及迟到结果过滤。
资格就绪不代表 GPU 已提交或画面已显示；新临时 slot ID 不回填 DTO 或 Command。

## 更新与渲染边界

相同引用的 metadata 更新复用 Anchor/Dependencies Arc、几何和已封闭纹理；
变化的完整 metadata 使用私有 display version，不进入项目 I/O。
同 owner/geometry 通过 `begin_streamed_materials` 更新：绑定不变用 Retain，
UV/采样器/绑定变化用 Resolve；成功后重新取得 owner/slot，不复用旧代际。
首次 source/shape/Model/ground/device 变化和部分 Cancel 切换可走完整准备。

Pending 保留“尚未切换”状态，错误撤掉派生画面，不显示混合来源 texels。
renderer 自行报告材质/纹理格式能力；合法完整作者定义不保证当前渲染器能呈现全部效果。
材质提交快路径不遍历 Model/draw/geometry，不代表整帧免除绘制或透明排序。

## 验证入口

```bash
cargo test --locked -p asset_preview material_draft --lib
```

显式 GPU 回归需独占设备，输出目录通过 `CELL_MATERIAL_OVERLAY_OUTPUT` 指定。
重点检查新纹理、UV/采样器、Alpha/双面、Cancel、来源退休及材质局部更新计数；
独立离屏证据不代替 App 接线、实际控件操作、保存重开或 Web 验收。
