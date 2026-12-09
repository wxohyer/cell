# ADR-0032：共享应用运行层与独立发布运行包

- 状态：已采纳，分阶段实施中
- 日期：2026-10-18
- 依据：用户批准[设计方案](../architecture/cell-player-and-release-design.md)与
  [重构计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)，要求总控、专职测试与并行开发，P4 完成时通知
- 实施起点：`cell_app` / `14fb6ae1`

## 背景

`cell_runtime` 已拥有设备无关调度，而应用安装、UI/Scene Host、资源和函数装配仍位于编辑器。
当前 `.cellpack` 交付完整作者资源，不能作为轻量播放器的预编译运行格式。

## 决策

1. 在 VM/RunSession 上方建立 `cell_player` 共享应用运行层。Editor 与 Cell 共用唯一生命周期、
   绑定、UI/Scene 运行驱动与函数执行路径；纯编译与 Project 作者权威不进入播放器。
2. 新增 `.cellapp` / `cell.runtime_package` v1，保持 `.cellpack` 的作者资源交换语义。领域 codec
   各自拥有运行 DTO，容器只负责结构、块、范围读取、预算和完整性，不新增 VM 或身份系统。
3. 运行包保留确切资源身份/版本、完整运行闭包和实例计划；剔除蓝图 presentation、作者历史和
   编辑辅助信息。UI 外观、场景组件、运行合同及固定旧版本按运行用途保留。
4. 本地文件、应用内置和 Web URL 使用同一有界容器。平台适配负责窗口、设备、读取与发行装配。
5. 本版只做光栅；pathtrace 为 Unsupported 占位，不启用光追/OIDN 构建或发行依赖。
6. 原作者权限与发行运行政策分别由宿主提供，不能从发布文件反序列化“已授权”证明。核心资源
   拒绝停止整个 Run，Busy 阻输入/VM 但继续退休与完成处理。

## 后果与迁移

按 P0–P4 先完成类型所有权、共享运行、容器/发布与 Native 文件运行；每阶段有独立测试证据与中文
提交。兼容重导出只指向唯一实现，迁移过渡桥接不形成第二个运行循环。源工程格式不做原地迁移。
Windows/Linux、Web、项目捆绑和性能各自有门禁；未验证的平台不能由 Native 编译结果代替。

P0 冻结 Header80 布局、逻辑内容白名单与读取预算；正式 codec 实施时登记格式和实际序列化边界。
发布包的摘要只证明内容一致，发行者信任和本地执行政策不是包的可自报字段。

## 替代方案

- 直接依赖整个 Cell Editor：保留作者依赖和启动开销，拒绝。
- 为 Cell 复制 Host/VM：行为、预算与修复分叉，拒绝。
- 将 UI/GPU/Project 全放入 `cell_runtime`：破坏纯逻辑运行内核边界，拒绝。
- 改写 `.cellpack` 删除作者数据：破坏资源交换和导入语义，拒绝。

## 验证

验收由[阶段计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)约束，实际证据写入
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md)。只有 P4 的独立发布/Native 产品闭环
通过才能报告 P4 完成；ADR 采纳不是实现或平台验收完成。
