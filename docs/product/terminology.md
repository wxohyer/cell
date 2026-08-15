# 术语表

| 术语 | 含义 |
| --- | --- |
| Blueprint | Cell 的运行时图与节点执行模型，主要由 `blueprint` crate 定义 |
| Editor graph | 编辑器中可选择、移动、连接和编译的可视图模型 |
| Runtime graph | 从编辑器图编译得到、可由执行器运行的图 |
| Pin | 节点的类型化输入、输出或执行连接点 |
| Document | Cell 工程中的持久化文档，由 `db` crate 管理 |
| Asset | 被统一管理的资源，具有不随重命名或移动变化的稳定身份 |
| Asset revision | 某个 Asset 的不可变历史版本 |
| Working copy | 正在编辑、尚未建立永久版本的资源状态 |
| Project checkpoint | 一组相互一致的 Asset revision 构成的工程快照 |
| Capability | 允许主体对指定作用域执行某项操作的稳定权限标识 |
| Scope | 权限规则作用的层级范围，例如工程、资源、Graph、节点或属性 |
| EUI | Cell 的保留式 UI 框架 |
| Shape | 蓝图节点、Pin 和连线的几何与绘制表现层 |
| Arena | 不承诺稳定 API 的实验、演示和回归验证区域 |
| Composition root | 创建平台资源并装配正式模块的应用入口，位于 `app/*` |

术语发生变化时，应先更新这里，再同步修改模块入口文档和公开 API 命名。
