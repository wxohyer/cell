# Open Recent 项目导航

File／文件菜单在“打开项目”后提供 **Open Recent** 子菜单。按最近成功打开的顺序列出最多10个项目，名称附带位置，空列表显示禁用的“暂无最近项目”。macOS使用原生子菜单，Windows／Linux／Web使用已有EUI标题菜单。

点击条目仍经过OpenProject语义命令与正式Provider打开路径；当前项目重复点击只提示已打开，不重置文档。菜单generation变化拒绝旧条目。选择冻结为具体ProjectSelection与Session generation，项目设置保存／放弃／取消沿已有确认流程；新的人机Open／Create／Import退休旧导航，保存失败后的普通Open不会消费旧Recent目标。运行与未确认Draft须先结束。

Native与Web普通打开共用原生命周期的全会话作者预检：任何未保存项目／资产作者状态会拒绝切换，既有Session、历史与HEAD保留。没有隐式保存或放弃；路径丢失、权限或租约失败沿正式打开错误报告，成功记录不在打开前置顶。预检不构成新作品Command。

已正式发布目录中的干净初始资产可能没有正文版本（`saved_revision=None`、正文revision0），
不应仅因这一字段拒绝切换。预检仍检查完整作者集、dirty、原ProjectRevision和cursor；
只有此类初始正文存在时，才额外要求原Session精确author cursor的全published证明。
未保存作者修改、尚未发布的目录创建、缺少证明或读取错误仍拒绝，不隐式Save，也不伪造Content版本。
该补充不把全局published前置条件扩到原all-saved-body的目录退休路径。

## 用户状态与平台

ProjectStoreProvider提供可选list_recent_projects／remember_recent_project导航端口，默认列表复用list_projects，默认记忆不写数据。Controller从成功安装的Session取得真实locator，独立用户状态任务保持最后10个成功打开的FIFO；纯刷新可以合并。Busy快照／本机根读取各自有界重试，不重试写入。记录失败只提示警告，保留已打开会话；列表读取失败保留上一份已知投影。

Native的Recent根读取是已知旁任务，可能与初始作者激活读取同一Session。
Recent任务仍pending时，作者激活准入先等待该lane，不消耗后续重试前沿；原initial加3次及10/20/40ms保持。
恢复后续接同一次正式Open、原sequence/session/generation，只完成剩余激活尾部，不重发Open或作品Command。
旁任务与准入 bookkeeping 不改变作者正文、历史或权限。该准入补充限定Native，Web行为保持。
本次合并发现、分源回归和双端实际边界见
[M6E5a作用域验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-merged-scope-e5a-2026-10-18/README.md)：本版Native同B保存后正常退出/新进程冷开与Web项目切换已实际通过。
Native初wait观察窗口错误保留，同原operation后继completed，未重发Open；不把界面说明当作完整平台或历史失败根因证明。

Desktop沿既有StorageScheme::User保存`recent-projects.json`，schema_version为1，最多10项、64KiB，路径必须为绝对DesktopPath。根目录复用CELL_USER_DATA_PATH／平台用户数据目录，不写入工程Content、Catalog、HEAD或Undo。每项含ProjectId、名称和locator；按locator去重置顶。Native窄Provider以OS文件锁保护整个读改写，跨Provider／进程共同锁定`recent-projects.lock`，2秒有界等待；完整索引沿Storage原子替换。锁文件不是作品权威。

Web沿已有WebProjectIndex和last_opened_at排序，通过BrowserProject(ProjectId)打开。ProviderReady即加载已有记录；成功打开存活的缓存Session也刷新已有索引，不另建Web历史。索引失败与项目打开成功分别处理。

NativeMenuItem新增可选children表示子菜单；macOS递归装配并保留叶项command、enabled、accelerator。共享描述变化触发既有菜单更新，不引入项目业务依赖到eui_winit。

## 验证入口

- `cargo test --locked -p cell_project recent_projects --lib`：重建Provider后恢复、同名／Unicode路径、去重置顶、数量与字节预算、独立Provider并发更新。
- `cargo test --locked -p cell_editor recent_ --lib`：真实菜单描述、EUI条目、正式Session切换、旧generation、当前项目不重置、缺失路径、普通Open退休旧continuation、Settings取消／放弃、未保存作者状态保持HEAD与历史。
- Native／Web构建、严格Clippy、格式、文档与依赖边界另验。真实Native菜单点击、关闭重开持久化与Web运行分别记录，编译不代替交互。

本轮证据目录为`/Volumes/App/codex/Cell-open-recent-20261014/`。

2026-10-14验收：相关8项回归通过（App 5、Provider 2、Native菜单描述1），严格Clippy、Native构建、wasm32检查、格式、依赖与文档检查通过。wasm32保留两项既有App告警，Native保留既有链接器告警。

macOS正式应用中创建独立RecentMenuQA工程，File子菜单将其置顶；点击EngineLesson条目成功切回正式工程。正常退出并重新打开应用后，Open Recent仍包含两个项目，EngineLesson位于首位；菜单AX与工程窗口证据保存于上述目录。正式EngineLesson的PR51 HEAD逐字节保持，课件内容未修改。Windows／Linux的EUI菜单与Web运行本轮没有实机验收，Web通过编译检查。
