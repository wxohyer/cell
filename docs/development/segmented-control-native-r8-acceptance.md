# SegmentedControl R8 Native 补充验收

用户于 2026-10-24 明确确认手动解锁后，已使用最终不可变 R8 包完成 Native 实际启动、
交互、Light/Dark 视觉和正常退出。此前的实现／自动／Web 记录见
[重构记录](segmented-control-refactor.md)，旧锁屏证据与 pending 回执保留原文。

## 准确版本与来源

源码提交 `b399f67748970ab364d4f27ead50d6847d51cee2`；逐一核对提交中 24 个冻结源文件，
与原 R8 清单一致。本轮当前工作区正在开发 Splitter，没有借用该工作区重建或替换包。
准确包为 `/Volumes/App/codex/cell-segmented-refactor-2026-10-24/verification/Segmented QA R8.app`，
bundle `dev.cell.segmented.qa.20261024`，签名后二进制 SHA：
`d766bbf6256b3f6c43cc60716c97209b45de823700f40f497dba6d0589d3fb30`。
启动前后摘要一致，strict codesign verify 均退出 0。

## 实际结果

- Native 报告 Desktop、1600×1000、PingFang SC／System；11 张原始 JPEG 是应用窗口范围，
  原始图像 3200×2064，未把桌面库存或编译结果当作启动证据。
- 三尺寸、320／180 block、省略、round、横纵、文字图标与纯图标、整组／单项禁用、
  空与全禁用组均实际验证；主代理复核了 Light/Dark 原图。
- 受控两组同步，同项重复不增加 Change；真实坐标拖动跨项和移出取消。
  四键循环跳禁用，Space、Return／Home／End、每组单 Tab 入口均有实际后态。
- Host 设值／重置保持计数不变；禁用恢复、动态追加／删选中末项／清空／恢复后重新选择正常。
  主题点击及四键往返保留受控 Monthly／下标 2／Change 9 和动态 Weekly／UserChange 1。
- ContextMenu 另外使用真实坐标指针证明 BlockAll：第一次外部点击只 dismiss，第二次
  Monthly 点击才选择并变为 Change 11；真实触发、条目选择关闭、禁用项和 Escape 正常。
- Switch／TextInput 完成邻近短烟测，未扩大为它们新的完整验收。
- 精确进程 PID 60266 经公开 `super+q` 正常退出；库存 `isRunning:false`，完整可执行路径
  的进程匹配为空，未使用 kill。原 100 项历史材料及四个旧关键回执 SHA 零差。

CUA indexed AX click 属于语义激活，不能替代物理指针命中；菜单外部点击因此单独做坐标验证。
一次旧 AX ID 被工具拒绝后使用新树恢复，原错误保留，未记成产品失败。
系统 VoiceOver、完整 IME、其它显示器与窗口尺寸、Native stdout/stderr 未在本轮验收。
正式 UiTree／Player 数据项作者能力仍维持原边界。

新增原始材料全部位于旧任务生成物下的 `verification/native-unlocked-r8/`；验证角色已停写，
没有覆盖旧文件。正式版本、运行序列、原图与摘要见
[Native 机器回执](evidence/segmented-control-native-r8-2026-10-24.json)。
