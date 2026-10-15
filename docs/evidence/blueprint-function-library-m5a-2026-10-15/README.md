# 函数库 M5A：Project 已保存内容导出证据草稿

日期：2026-10-15。源码基线 `054a5c511a0a64316e246d6e7a363bc82100b33a`，本目录仅涵盖 Project 的 SavedOnly 资源包入口，不代表 App 静态 publisher、发行包、Native/Web 离线、GUI 或 F22 性能已验收。

## 行为与边界

[Project README](../../../project/README.md) 说明新增 `export_saved_resource_package`。
该入口复用 CELLPKB1/schema1 和现有 codec/budget，默认作者导出不变。current 保存镜像与历史 pin 的正文、引用和全部 Blob 都从确切保存版本读取；dirty 草稿不导出，也不隐式保存。每个资源先授权可见性，再读取保存状态；实际返回 project/PR/asset/revision/role/长度/SHA 和完整角色集合再核验。

首尾保留原 ProjectRevision 与 author cursor。目录选择、路径、显示名称与标签属于同一捕获的当前 Catalog 元数据，不能称作历史路径；正文/引用/Blob 才是确切保存镜像。返回只读版本清单派生自同一实际编码包，供上层对比冻结运行闭包，不形成第二份作者或依赖权威。

## 验证

- 新入口 Native **7 通过、0 失败、0 忽略**：integration 6 项与实际 Desktop asset.view 拒绝 1 项，使用 `memory-first-authoring` 正式 feature。[完整日志](native-saved-export.txt)。
- 原 codec 与历史路径 Native **6 通过、0 失败、0 忽略**：resource_package 3、package_history 1、resource_package_session 2。[完整日志](native-existing-codec.txt)。
- wasm32 共享代码检查通过，使用 `memory-first-authoring`：[原始日志](wasm-check.txt)。新 Native tests 明确 cfg 排除 wasm，不能宣称真实 Chrome 执行。
- 精确命令和环境见 [commands.json](commands.json)，最终源身份见 [source-sha256.json](source-sha256.json)。

新集成覆盖 old pin/current saved/dirty author 三镜像区分、实际 sealed import 与冷重开、保存引用不跟随 dirty 引用、默认作者导出仍含 dirty、无 published bytes 拒绝、取消/陈旧 PR 零写、损坏与缺失 CAS 拒绝、companion 固定点、共享辅助块的完整角色。

初始权限测试有两项测试准备问题，原日志保留：

1. [隐私编译错误](initial-privacy-compile.txt)：测试最初作为 resource_package 子模块，不能访问 open::DesktopProjectSession 的私有测试准备字段。经批准只将 Native test module 注册移到 open.rs，未放宽生产字段或权限。
2. [未保存 fixture](initial-unsaved-fixture.txt)：仅 CreateAsset(Binary) 没有 published content，SavedOnly 返回 InvalidRequest，未走到预期 Blob 权限拒绝。这不是生产授权缺陷。之后用正式 ReplaceAssetContent 保存 [1,2,3]，先证明良态可导出，再安装 asset.view Deny；[修正 fixture 单项通过](native-fixed-permission-fixture.txt)。最终另补 SavedOnly 的前置可见性授权，并完成上述 7 项复验。

没有复制权限、执行批准、个人状态、缓存、Worker 状态或运行输出。此阶段没有执行 guest，没有新建 Runtime、项目 serializer 或发布格式，没有修改原作者格式版本。
