# 基础 PBR Material Inspector

基线 `8ee27443`；本段接入已有基础参数 Command，仍不表示 RT5 全部完成。

## 实现与来源

Material 登记正式 Inspector，表单保留 11 个 f64 基线／Draft 值和完整身份租约。
App 通过现有唯一 ProjectSession 授权读作者正文，确认调用同一 prepare／apply_prepared。
读任务尚未退出时，最多保留一份冻结确认请求；读回执消费后重新核验版本和权限。
迟到 Applied 先消费确定的 Project 结果，再判断是否回填当前表单。退出 busy 保留同版本拒绝候选，
退役旧控件，不自动重试；取消／失焦仅丢弃未提交 Draft。

当前中央画面是保存版本，界面明确标注。未保存作者与 Draft 的派生预览在下一阶段接入。
不克隆保存快照以冒充作者版本，不建立私有正文、Revision、Session 或 Undo。

## 无窗口及编译验证

- Inspector 7 项 CPU 回归通过，包含 100 次 Update 零作者修改、旧控件／身份／权限拒绝、
  同版本 Rejected 退出 busy 保留候选，以及真实布局／每控件数字 glyph 绘制。
- App material 筛选 24 项通过、1 项 QA 生成器显式 ignored。
- 真实 CellEditor.update 连续帧回归通过：Apply 和 Save 后安装当前保存版预览。
- 同 Session live-author Oracle 回归通过；第一次 Undo Save 恢复保存前 dirty 作者状态，
  第二次 Undo 才撤销参数，再分别 Redo。
- Native desktop 启用 pathtrace 的最终编译通过；default-feature wasm32 库检查通过。
- 既有 PreviewDocument 构建及读取取消回归通过。

## Native 实窗证据与当前门禁

实际键盘编辑粗糙度、Cancel、Apply、Undo／Redo、CmdS 均已操作；Content 文件确认保存为 0.35。
重启修复版本后，0.35 保留，四个标量控件均可见，中央球体保存预览正常。
再次修改为 0.45 并保存，实窗复验发现新预览被旧缓存阻挡；原失败截图和回归日志保留。
最终缓存修复版已补做实窗重复：从保存值 0.45 开始，草稿 0.6 取消恢复 0.45，
确认 0.55、CmdS 后中央球体持续显示，无需切换标签或重试；退出应用并重开同项目，
Inspector、预览说明和 Content 均保留 0.55。截图为 `native-final-save-stable.png` 与
`native-final-reopen-stable.png`。此前锁屏和旧缓存失败证据保留。

最终包 SHA-256：`31076eeefa6df831fae100c28b60e676d85a6d8a12431b5467298d9ae77f4878`。
原始日志、截图、QA 项目及检查清单位于 `/Volumes/App/codex/Cell-raytrace-qa/rt5/material-app`，
frontend 回归位于 `/Volumes/App/codex/Cell-raytrace-qa/rt5/material-inspector`。
QA 材质含一张浮动基础颜色纹理，revision=null；固定 pin 另由后端项目回归验证。

## 缺陷与修复

1. 四个 scalar 控件初始宽度为零，AX 可编辑但视觉空白。改为按 VBox 可用宽度 stretch；
   CPU 实际宽度 248、高约 28、数字 glyph 可见，Native 实窗可见性已经复核。
2. 预览 Busy 原来被当永久失败；补 typed 有界重试，100ms、最多 32 次，预算等真实错误终止。
3. 高频作者 metadata 读取竞争资源门禁；持有已授权有效投影时，暂缓当前读取期间的竞争查询。
4. 旧 dataSome 在刷新来源 key 前提前返回，且缓存 ProjectRevision 可能因 Busy 未更新。
   只有当前项目／版本匹配的旧 bundle 才阻止重读，确定 Applied 回执立即推进投影缓存 epoch。
5. 通用 Save／Undo／Redo 退休作者投影，重新读现有 Session；不把保存预览当作者值。
6. Rejected 候选曾在 busy→idle 被清空；保留同版本候选并退役旧控件，仅再次明确 Apply 才发请求。

先前失败均保留，后续通过不覆盖原始日志。实际浏览器输入、作者／Draft 画面及纹理控件仍未验收。
