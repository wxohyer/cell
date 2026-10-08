# Cell 当前格式基线

从 2026-10-04 起，Cell 自有文件与协议使用 `cell-baseline-1`。2026-10-07 的 Blueprint
作者模型拆分将 Program、Library、UI、Scene、Prefab 五类信封版本提高到 2；其它登记格式
保持各自版本 1，格式登记自身仍为版本 1。
旧项目与独立作者文件已经退出支持范围；新项目必须重新创建。旧 decoder、隐式版本转换、
格式 opt-in 和升级菜单均不属于正常读取入口。读取失败保留原输入，不尝试其他历史解析器。

## 真实登记与检查

[机器登记](format-baseline-registry.json)是当前格式目录的唯一来源。
`scripts/check_format_baseline.py --check` 核对实际 Rust header、必填 generation、版本常量、
身份拼写、所有生产 envelope 的覆盖，以及自动化公开的相同 JSON。
登记的格式类数、envelope/读取投影数和实际序列化边界由检查器输出；
同一格式的多个 codec 不重复登记为新格式。
编解码拒绝与保存重开仍由各所属 crate 的测试验证，静态检查不能代替运行验收。

序列化 inventory 只排除能证明为 test-only 的具体 Rust item/module，不在首次
`cfg(test)` 处截断文件。测试子模块声明、static 和 inline module 后的生产代码仍受审计；
字符串、注释与生命周期不会改变 item 边界，offset 与换行保持原样。
`cfg(any(test, feature = ...))`、未知 cfg 和不能确定边界的字段/参数属性保留生产可能性；
inner cfg 只作用于其所属作用域，const-generic header 不能冒充函数 body。
这是一套保守词法 inventory，不是 Rust 类型分析或完整数据流证明。`--self-test` 同时
检查过滤/误删反例与原有的 generation、family、版本及登记缺失负向 cases；新增实际
serializer 必须人工登记具体用途，不自动生成白名单。

作者资源、剪贴板、Icon Pack、设置和性能报告通过自己的身份字段校验。
Project Manifest 沿用 `format/format_version`，性能报告沿用 `schema`，Automation 沿用
`version/protocol`。Project Head、Session、发布日志、租约和 Remote 请求等固定角色格式没有
`schema_id` wire 字段；它们由唯一端口/规范路径与具体结构识别，登记以 `fixed_role` 明示，
并独立校验 `format_generation` 和当前版本。不得把登记中的逻辑 ID 声称为并不存在的 wire 字段。

所有基线标识必须显式存在，Serde 不补默认 generation。缺失 generation、错误身份、未知版本
都拒绝。新基线并不接受旧文件中恰巧相同的数字 1。正文内部的 Transform、曲线点、Slot、
资源引用、命令参数等 DTO 由所属 envelope 约束，不重复套文档头部。
登记的Arena作业快照及其codec helper执行相同检查；只纳入显式登记的源文件，不把其它
实验输出一并定义为当前生产格式。渲染作业快照是派生回放文件，不是Project作者资产。

## 保持的作品合同

Blueprint 作者节点 `NodeData` 只保存逻辑；图的 `GraphData.presentation` 持久保存按稳定
NodeId 索引的布局。Program/Library 以及内嵌 attachment 的 UI/Scene/Prefab 都严格要求版本 2，
即使没有行为或节点也不能接受版本 1。Prefab 外层与内嵌 Scene 的版本必须同时为 2。

旧版本只可通过显式迁移 API 读取原始字节并返回独立候选；正常 codec 不调用迁移、不写回
输入，也不接受缺失或未知的 metadata。调用方保留原始资源字节、Revision 和 Undo/Redo 历史，
候选的确认与发布仍经过 ProjectSession 的正式 Command/Transaction，迁移 helper 不拥有存储。
schema_version 是作者正文根字段；Memory 存储与磁盘存储遵守同一根格式，不能建立影子正文、
独立持久化或新的历史权威。

此次断代只重置格式代际。稳定 ID、AssetRevisionId、ProjectRevision、发布 generation、
Undo/Redo、权限、事务日志与当前会话恢复保持原语义，不能当作文件 schema 重置。
第三方 glTF、纹理编码、KSplat、WGSL/WGPU、算法 profile 和派生缓存版本遵守自己的规范。

ProjectSession 是作品唯一权威。连续交互先 Draft；确认后一次 Command，准备不写权威，
取消与无变化不增加历史。失败与未知写结果沿现行恢复/回执处理，不能以删除旧格式支持为由
删除新作品的恢复能力。

## 相机组件与预演

同一 Entity 使用 Transform、Camera 和至多一个 Orbit/PlanarMove/Fly 控制器。控制器存储配置，
运行姿态属于运行副本。参数编辑、控制器替换与删除经统一 Scene/Prefab Command；替换类型分配
新组件 ID，精确旧引用须先显式解绑。删除 Camera 同事务删除控制器并清除显式主相机。

场景没有指定主相机时，从当前实际显示的编辑相机冻结运行后备视角；这个相机和运行导航状态
仅存在于运行内存，停止后丢弃，不保存到 Scene/Prefab、Project 历史或个人视图偏好。
有效显式主相机优先；已经指定但失效的主引用保留错误，不用后备视角掩盖问题。

## 声音组件

当前 Scene/Prefab 基线包含 AudioSource 的有界纯配置和 AudioListener；Scene 另外可选
`main_audio_listener` 组件身份。声音 clip 是既有 AssetRef 的浮动/精确版本引用，WAV/MP3/OGG
保持第三方原始编码，不新增 Cell 声音文件 envelope。播放游标、PCM 和设备属于运行内存。
未绑定 clip 可保存；精确绑定按同一权限/版本校验提交与重开。Prefab 不保存主监听器。

## CLI 与 MCP 输出

本机 Socket 使用正式请求/回执 envelope 与 request ID 校验。独立 CLI stdout 使用自己的只读包装：

```json
{"format_generation":"cell-baseline-1","schema_id":"cell.automation_cli_reply","schema_version":1,"value":{"ok":true}}
```

`value` 是该 CLI 调用的实际 JSON 结果，示例只展示包装形状。这个外层没有 instance/request ID，
不能冒充 Socket `ResponseEnvelope` 的关联回执。错误同样使用此 CLI 格式；日志输出到 stderr。
标准 MCP JSON-RPC 传输继续遵循 MCP 合同，不额外包装 Cell CLI 头部。

## 文档与历史证据

当前架构与模块 README 以本基线和源码为准。带日期的历史设计、ADR 与验收日志保持当时的数字、
版本和结果，不能作为当前支持声明。历史源码路径已删除时以 plain text 和真实基线提交标明；
不存在的日志明确标记不可用，不补造验收证据。
