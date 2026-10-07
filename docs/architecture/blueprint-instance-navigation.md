# 蓝图实例组合与编辑导航

## 范围

纯 Blueprint 使用现有 `BlueprintProgramDocument`、资源 Binding 和公开接口组合。
父蓝图引用子资源，在运行时创建独立子 Owner/Instance；同一资源可以重复实例化，
实例变量、任务、事件与生命周期独立。代码来源可以是 Inline 或 Shared Library。
不新增作品格式，不复制子资源正文，不引入版本转换；当前基线仍为 v1。

## 生命周期与引用

`blueprint.create(resource)` 是正式 Host Task，接受授权运行闭包中的确切 Blueprint
资源，返回 Preparing Owner 句柄。`blueprint.start(instance)` 在同一运行安装安全点
挂载候选并触发一次 `blueprint.ready`；开始前允许直接父 Owner 初始化公开 Property，
函数、任务和属性读取仍由既有公开 ABI 的 Preparing 门禁拒绝。
`blueprint.close(instance)` 只接受自身或直接子蓝图，按子树后序关闭。
Ready 子蓝图执行一次 `blueprint.closed`；未启动候选静默退役。

资源引用与接口导入经现有 Project Command、领域 Adapter、完整 SemanticRef、
稳定 Export/Port、版本与类型校验。运行使用冻结的资源和编译程序，不读 Widget 或
作者最新内容；同步函数、跨实例 Task、公开 Property 与 Signal 沿用统一内核。
Create 的取消、父关闭或安装失败清理候选；迟到票据不得留下孤儿实例。
Start/Close 通过安全点执行，调试安装只接受确切 effect 的一次性许可。
实例创建深度和数量受既有 Owner/Instance/Task/资源预算限制。

## 导航与全屏

蓝图编辑器的导航条置于真实画布上方。选择资源 Binding、创建蓝图节点、公开调用或
函数/任务调用后，“打开所选引用 / 实现”解析准确目标。资源查询经过授权会话端口，
异步读取绑定原 Project、Asset、作者版本、选中节点与会话代际，迟到结果不能改变
另一作者视图。固定历史版本进入只读视图，不作为当前可写资源打开。
临时 Busy 只对当前读取阶段做有界重试，保留原请求身份和版本，不重放已完成的读取；
权限拒绝、Revision 冲突和其他非 Busy 错误立即结束本次导航。

面包屑保存有界的 Project/Asset/Definition/Graph 路径，点击祖先截断后续层级。
名称仅用于展示；同名资源仍以完整身份区分。导航取消尚未确认的 Draft，不改作品
正文、Revision、dirty、历史或已提交结果。

Command+空格与 Ctrl+空格统一转换为 `view.blueprint-maximize` 意图，菜单和按钮
执行同一处理器。最大化保留编辑 Widget 和标题栏，暂时隐藏其余工作区与兄弟分栏；
再次触发恢复原布局。临时投影不进入持久布局快照，也不写作品。
文本编辑、Modal 和运行独占状态不能抢占此意图；组合空格不得触发裸空格的试跑。
系统截获快捷键时，可使用标题栏按钮或“视图”菜单执行相同操作。

## 实施与验证

先扩展正式 Host 合同与子实例安装，再接入导航和暂态布局，最后建立测试作品。
验证覆盖两实例状态隔离、Preparing 初始化、三层关闭、暂停/取消/调试安装、
完整引用身份、面包屑回溯、迟到读取、作者不变及布局恢复。
Native 按钮、实际快捷键、运行输出和保存重开单列验收；wasm 编译不代表浏览器验收。
