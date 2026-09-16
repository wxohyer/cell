# 本机项目文件夹导入浏览器

Web 操作入口是“文件 → 导入项目… → 选择项目目录…”，最后一步通过真实按钮点击打开系统目录
选择窗口。前置对话框保持可见并提供取消，避免 Canvas 命令延迟导致浏览器用户激活失效时无提示挂起。

`ProjectLifecycleRequest::import(ProjectImportRequest)` 是 GUI、Agent、CLI 共用的生命周期命令。
宿主通过 `ProjectLifecycleCommands` 绑定 `project.lifecycle.import` 授权，委托
`ProjectStoreProvider::import_project`；Web Provider 实现导入，其他 Provider 默认 Unsupported。

输入是完整 `.cell` 工作区目录内的 `relative_path` / `bytes` 文件列表。浏览器文件选择适配器只负责
用户授权的目录读取、移除顶层目录名和预算预检。项目层再次校验，界面不直接写 IndexedDB。
必须包含 `project.json`、`Content/` 与隐藏的 `.cell/` 权威状态；仅复制 Content 不能恢复项目身份。
此入口不是 GLB/ZIP 导入，不重新导入资产，也不重新分配资产 ID。

## 校验和发布

1. 最多 20000 个文件，合计 512 MiB，单文件 256 MiB，路径最多 1024 字节；拒绝绝对路径、
   反斜杠、重复路径、路径穿越与控制字符。宿主应在读取 File 字节之前执行同等预算预检。
2. 忽略 Finder 元数据与 Desktop 会话锁/心跳；保留 project.json、Content 与其余 `.cell` 文件。
   未保存到磁盘的内存修改不属于导入内容。导入源需先在 Desktop 保存，导入期间不要修改源目录。
3. 在隔离 MemoryStorage 中通过正式只读 ProjectResourceSession 重开验证 Head/Catalog/Session，
   核对 Manifest 的项目身份、入口以及 Content 与保存版本；逐一验证所有历史/当前资源 Blob 的长度与摘要。
   需要 Desktop 恢复/迁移的未完成工程会被拒绝，不在浏览器猜测修复。
4. 保留原 ProjectId。浏览器已经存在此身份时返回 AlreadyExists，绝不覆盖。用户从“打开项目”打开已有副本。
5. 取得项目 Web Lock，在每次导入独有的 WebHybridStorage 数据库写入文件、通过正式 Web Session
   重开并建立当前浏览器宿主权限，最后才在现有项目索引登记。模型、贴图、作者身份和原资产版本均保持。
   Host 权限的建立沿用 Web 打开流程，可能产生新的项目发布 generation；不修改原资产 revision。
6. 项目索引保存导入数据库名；旧项目缺省仍使用原有数据库命名。所有索引更新取得统一 Web Lock
   后重新读取再发布，防止不同标签页的索引互相覆盖。关闭页面后可通过原 Provider 重新打开。

索引是可见性边界，未完成的暂存不会出现在项目列表。存储写失败返回明确错误；索引提交错误的结果
可能未知，必须先查看项目列表，不能盲目重试。常规暂存失败会尽力清理本次复制的文件；浏览器在导入
中途崩溃/关闭可能留下未登记暂存数据库，不会覆盖已有工程。当前不提供自动清理浏览器孤立数据库的能力。

## 验证

```bash
cargo test --locked -p cell_project --lib project_import
cargo check --locked -p cell_project --target wasm32-unknown-unknown
CHROMEDRIVER=/path/to/chromedriver \
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=wasm-bindgen-test-runner \
  cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_project_import
```

浏览器回归覆盖真实生命周期命令、导入后读取原 Blob、关闭重开、身份保持、重复导入不覆盖和无效包不登记。
接口约束遵守[输入、命令与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)。
