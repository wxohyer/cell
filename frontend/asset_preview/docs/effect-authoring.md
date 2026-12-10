# 特效参数编辑

`EffectAuthorInspector` 提供特效参数表单，`EffectDocument` / `EffectPreview` 呈现当前作者或草稿效果。
表单产生 `EffectApplyRequest`；Host 负责授权读取、原 ProjectSession 命令、回执与保存。
源码入口：[表单](../src/effect_author_inspector.rs)、[文档](../src/effect_document.rs)、[预览](../src/effect_preview.rs)。

## 字段范围

- 按体积层编辑采样质量、消光、密度、噪声尺度、流动频率和已有颜色关键帧的线性 RGB。
- 高级参数包括随机种子、烟气/烟灰、翻卷/平流、噪声旋转/扭曲、管道密度/流速与点火颜色。
- 未提供对应层、管道或点火定义时禁用相关控件；不解释课件阶段或具体模型节点。

## 实时烟火

在文档工程中打开 Scene，使用工具栏的「导入特效」选择[营火 Effect](../../../three_d/src/effects/fixtures/campfire.celleffect)。
从项目资源浏览器打开导入的 Effect 后自动播放。
「实时烟火参数」中横向拖动浮力或火焰亮度会直接更新视口中的流体。松手提交一次项目命令，按 Esc 放弃草稿。
撤销、重做和保存使用主编辑器的项目操作。保存并重开后，以存档的发射器、网格和参数重新开始模拟。

正式视口与试炼共用 `render::fire_preview` 的稀疏预览，由独立 `cell_fire` 求解。
体积合成接收主编辑器的线性颜色和不透明深度，固定步跟随提交成功的前台呈现回执。
底部状态显示实测呈现帧率与模拟步频。设备须支持半精度、至少八个计算存储缓冲区和四个存储纹理。

## 草稿、命令与恢复

在粒子层级选中发射器、锚点、表面或体积后，聚焦视口并按 G、R 或 S 进行平移、旋转或缩放。
X/Y/Z 约束轴，直接输入数值后按 Enter 或左键确认，Esc 或右键恢复原视图结果。
视口只在当前采样帧预览空间候选，确认后沿用一次 Effect 作者命令和项目撤销。
属性面板有待确认的修改时，需先应用或取消该草稿，避免视口操作替它提交。

输入仅更新有界 Draft，不编码全文、不发命令，也不改变作者修订、dirty 或 Undo。
Apply 校验完整定义，经 `effect.replace_document` 进入原 EffectAdapter / ProjectSession；
未编辑曲线、资源引用、路径、遮罩和锚点完整保留，无变化不新增事务。
Cancel 只丢弃未提交草稿。交互期间暂停普通自动发布，结束后沿既有静默期恢复，恢复日志照常同步。

`EffectAuthorVersion` / `EffectViewLease` 绑定项目、资产、项目修订、作者修订、
正文 hash 和视图租约。Host 同时冻结原文档会话的视图基线，确认时从该基线准备和提交同一命令。
文档会话先接受修改，随后按正式项目保存策略发布。

Unknown 保留原文档会话和绑定该命令的结果票据。「核实写入结果」使用原票据查询，保留尚未确定的状态。
切视图后，Host 仍须消费原请求的确定回执；保存、Undo/Redo 和权限变化后重新读取。

## 预览边界

只使用内置贴图的粒子文档从当前已授权作者投影启动预览，新建后即可播放。
已授权作者数据更新时，同一文档的播放位置保持连续。
作者数据和草稿编译成临时 EffectProgram。项目贴图与模型沿用原授权快照，引用集合变化时等待重载。
取消草稿恢复当前作者参数，Saved ResourceVersion 由项目会话管理。
同一完整 `TimeSample` 的最近一次成功求值可复用，来源或作者程序变化即失效，失败不缓存为成功。
体积使用静态渲染器的不透明深度快照；Gaussian、体积和粒子在 Host 同一 encoder 的受控 pass 中绘制。

## 验证入口

```bash
cargo test --locked -p asset_preview effect_author --lib
cargo test --locked -p asset_preview effect_preview --lib
```

重点检查连续 Draft/一次 Apply、取消、基线与权限退休、Unknown 核实和资源闭包保持。
领域正反 Diff 与无变化由 `scene_editor` 测试覆盖；CPU 测试不代替 GUI/GPU 验收。
