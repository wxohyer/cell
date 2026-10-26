# 特效参数编辑

`EffectAuthorInspector` 提供特效参数表单，`EffectDocument` / `EffectPreview` 呈现当前作者或草稿效果。
表单产生 `EffectApplyRequest`；Host 负责授权读取、原 ProjectSession 命令、回执与保存。
源码入口：[表单](../src/effect_author_inspector.rs)、[文档](../src/effect_document.rs)、[预览](../src/effect_preview.rs)。

## 字段范围

- 按体积层编辑采样质量、消光、密度、噪声尺度、流动频率和已有颜色关键帧的线性 RGB。
- 高级参数包括随机种子、烟气/烟灰、翻卷/平流、噪声旋转/扭曲、管道密度/流速与点火颜色。
- 未提供对应层、管道或点火定义时禁用相关控件；不解释课件阶段或具体模型节点。

## 草稿、命令与恢复

输入仅更新有界 Draft，不编码全文、不发命令，也不改变作者修订、dirty 或 Undo。
Apply 校验完整定义，经 `effect.replace_document` 进入原 EffectAdapter / ProjectSession；
未编辑曲线、资源引用、路径、遮罩和锚点完整保留，无变化不新增事务。
Cancel 只丢弃未提交草稿。交互期间暂停普通自动发布，结束后沿既有静默期恢复，恢复日志照常同步。

`EffectAuthorVersion` / `EffectViewLease` 绑定项目、资产、已发布版本、作者修订、
会话代际、原编辑游标、正文 hash 和视图租约。确认不替换成最新基线。
默认会话模式先接受修改，随后显式保存或既有自动保存策略发布；持久模式沿正式 prepare/apply。

Unknown 保留原 Session、Command 和可用的 opaque outcome ticket，禁止再次应用。
“核实写入结果”只核实、不重放；不支持 ticket 的 provider 明确保留未知状态。
切视图后，Host 仍须消费原请求的确定回执；保存、Undo/Redo 和权限变化后重新读取。

## 预览边界

Author/Draft 编译成临时 EffectProgram，只使用原授权快照及相同资源引用集合。
闭包变化时等待重载；取消恢复当前作者参数，不改 Saved ResourceVersion。
同一完整 `TimeSample` 的最近一次成功求值可复用，来源或作者程序变化即失效，失败不缓存为成功。
体积使用静态渲染器的不透明深度快照；Gaussian、体积和粒子在 Host 同一 encoder 的受控 pass 中绘制。

## 验证入口

```bash
cargo test --locked -p asset_preview effect_author --lib
cargo test --locked -p asset_preview effect_preview --lib
```

重点检查连续 Draft/一次 Apply、取消、基线与权限退休、Unknown 核实和资源闭包保持。
领域正反 Diff 与无变化由 `scene_editor` 测试覆盖；CPU 测试不代替 GUI/GPU 验收。
