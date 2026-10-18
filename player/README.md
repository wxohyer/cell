# Cell Player

`cell_player` 提供编辑器预览、独立 Native 运行器和 WASM 运行器共用的应用运行生命周期。
本次迁移对应 [P2 计划](../docs/development/cell-player-refactor-plan.md)。

## 当前职责

- `ApplicationRun` 唯一拥有 `RunSession`、根 Owner、根实例和首次普通 tick 标记。
- 实例安装、完整身份校验、对象注册、启动顺序、失败回滚、暂停/恢复、调试和停止均使用同一实现。
- `RuntimeDescriptor` 为独立运行器提供纯运行输入；`RuntimeInput` 是冻结输入的只读适配合同，
  编辑器保留既有冻结正文与库准入校验，通过泛型借用接入，不复制编译程序或资源正文。
- `ApplicationHost<A>` 承接运行资产物化、对象绑定、UI Slot 和子实例准备；运行 Host 继续实现
  `cell_runtime::HostDispatcher`。两者均不接受作者写入入口。
- 独立运行默认关闭编辑器诊断快照；编辑器通过 `start_with_options` 显式启用原诊断预算。
- `require_pathtrace` 明确返回 Unsupported；本版仅支持光栅，不链接光追管线。

## 依赖与过渡边界

本 crate 只依赖 `blueprint`、`blueprint_definition`、`cell_runtime` 和 `cell_id`，不依赖
编辑器、Project、frontend、编译器或 app。Host 授权继续由实际宿主决定；库类型候选不等于授权。

编辑器 `application_run` 仅保留作者检查访问器和薄适配器，所有入口委托本 crate，不保留第二份
循环或状态。目前 UI/Scene/函数 Host 仍由 app 注入；其运行实现和平台服务在 P3 迁移，发布容器、
读取预算、加载/切换异步状态机由后续阶段完成。这里的 RuntimeDescriptor 是内存中的已准备输入，
不等于发布文件 codec，也不宣称已完成独立项目运行验收。

测试涵盖不依赖编辑器的真实 Blueprint 启动变量写入、暂停/恢复、停止退休、固定版本冲突与域准备
失败回滚；测试执行与 Native/Web 实机验收由总控测试代理统一报告。
