# 可移植资源包

`.cellpack` 是资源交换格式，与完整 `.cell` 工程文件夹导入不同。包包含所选资源、所选目录
内资源及其传递依赖；不包含编辑器设置、项目权限、历史或源项目身份。空目录不单独打包。

## 统一入口

- `export_resource_package` 从活动 `ProjectSessionPort` 读取一个固定 ProjectRevision 的
  作者正文和完整依赖。已确认、未保存的修改会被导出；导出不创建工作副本、不改历史。
  Domain Adapter 可通过 `packages_with_referenced_assets` 声明关联产物的归属记录；
  `resource_package_companions` 按已授权的目录关系反向发现这些记录，并以固定点展开其
  正向依赖。单独导出模型也携带来源记录与关联动画；项目层不识别具体领域格式名称。
- `import_resource_package` 在解压和验证后，通过已有 begin/stage/seal/prepare/apply
  导入协议发布。全部资源及生成目录是一笔事务，可一次 Undo/Redo。
- Host 负责本机文件选择、保存和浏览器下载。GUI、CLI、Agent 传相同 bytes、目的目录和
  expected revision，不能直接写项目目录。包导入失败不回退到普通文件复制。
- Cell Editor 在改变项目之前先完整校验包；随后通过正式 `MigrateDomains` Command 将旧项目
  升级到已注册领域要求的持久化 epoch（含迁移备份），再以迁移后的 revision 提交资源图。
  迁移与导入的回执分别消费；损坏包不会触发项目升级。

每次导入在目的位置生成 `Imported Package` 目录，重名时使用编号，目录内保留源资源相对
Content 路径；已有资源不覆盖。Session 为所有候选分配新资产和版本身份，领域 Adapter 的
`prepare_package_document` 按类型重映射跨资源引用、域内身份和固定版本引用。包提供的
依赖不是权威，规范正文会再次经过领域引用、权限、关系和保存校验。

Image、Audio、Font、Binary 和 `gaussian-splat` 是明确的原始字节资源，沿现有 content-only
发布路径整体复制，不创建领域 WorkingCopy，也不改变资源打开方式。`.ksplat` 与 `.ply`、
`.splat` 均分类为 `gaussian-splat`。带辅助块的模型、纹理等继续复用领域验证和暂存块。

## 传输格式与限制

v1 是单个 gzip 流：8 字节 `CELLPAK1`、8 字节小端 JSON manifest 长度、manifest、按
manifest 顺序排列的原始对象字节。manifest 包含版本、来源资产/版本身份、路径、类型、
正文、依赖及对象摘要/长度；对象使用 SHA-256，JSON 拒绝未知字段。压缩包不能包含额外
gzip 成员或尾随字节。路径使用 `AssetPath` 校验，从不作为宿主磁盘解压路径。

压缩输入和内容各最多 512 MiB，最多 2048 个资源、4096 个对象、16384 个块/依赖引用。
领域正文每个最多 2 MiB、总计 16 MiB；manifest 编码最多 80 MiB。辅助块继续遵守每块
4 MiB 的正式暂存上限。读取声明长度、总量、摘要和源/目标版本均须验证；缺失依赖、重复
身份/路径、未知 schema、损坏对象和不支持的领域会在发布前失败。

当前只打包每个资产的当前版本。指向历史版本的固定引用，以及指向有未保存修改资源的
固定引用，明确拒绝导出，避免错误替换版本。原始字节资源沿用现有完整 content 的发布和
Undo 内存记账；默认项目历史预算为 64 MiB，超过预算的单次原始资源包会拒绝导入。
导入目前在内存中持有有界包内容，不宣称任意大文件流式零拷贝。

## 验证

`cargo test --locked -p cell_project --test resource_package` 验证传递依赖、固定版本、共享
辅助块、新身份、单次撤销/重做、保存重开、8 MiB 原始高斯源及损坏包不改变项目。
主编辑器和 Web 还需验证实际选择、下载/保存与右键入口；编译不代表交互验收。
