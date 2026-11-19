# Project Browser 文件管理器定位

## 使用行为

对资源、文件夹、项目根，或 Asset View 空白处的当前目录打开右键菜单。
macOS 显示 **Show Location in Finder**。有独立本机文件的资源、实体目录和项目根可直接选中。
当获授权的逻辑资源缺少独立本机文件时，定位已核实的工程包，状态栏说明资源位于该工程内。
Windows 使用 Shell 单项选中；Linux 先用 FileManager1 选中定位，服务不可用时打开所在文件夹并明确提示未选中。
只读项目可用，Web、Remote与没有本机定位能力的Provider隐藏入口。
项目根或所选文件夹不存在、路径类型不符、经过符号链接或遇到其它读取错误时，报告失败。
定位操作只读，无需保存或生成任何文件。

## 边界

人机输入沿现有Input/EUI菜单解码到`ContextCommand::RevealInFileManager`，Browser reducer
重新核实来源、条目、browse/select/context能力，输出完整`ProjectBrowserAction`。
控件只保留宿主标签与epoch，不拥有本机路径，不改变多选、ProjectRevision、dirty或Undo。
source root/generation或host epoch变化关闭旧菜单，迟到动作不能定位另一个Session。

Controller核实当前session epoch、project root、source generation与来源，再在已有Native
ProjectTaskHost中执行只读定位。Session可选`query_local_project_root`核实project.view、完整
身份、精确PR、recovery和当前settled Head；它不依赖main权限，不读取作者正文。
当前 Explorer 快照按持久 EntryRef 解析目标，asset 另核实 asset.view。有实体投影的资源位置为
绑定根目录下的 `Content/<AssetPath>`。逐段检查实际文件／目录类型、拒绝符号链接，
canonical 后校验 Content 边界。仅当资产路径组件确实不存在时，使用已授权的工程根。
后台结果携带原host epoch，切换后的窗口不把旧结果报告为当前项目成功。
预览读取导致Busy时，每个定位／快照／授权读取阶段复用Project既有有界只读退避，
保持原身份和PR；不重放已经完成的读取，也不重试OS启动或任何作者写入。

此操作是只读系统导航，不是作品Command。所有作品编辑仍走统一Project Command。
没有新增作品格式、依赖或另建存储／历史权威。

## 平台 Host

| 平台 | 窄适配 |
| --- | --- |
| macOS | `/usr/bin/open -R`，路径作为独立OsString参数；不经shell |
| Windows | COM worker中SHParseDisplayName＋SHOpenFolderAndSelectItems，完整UTF-16路径；PIDL与COM均RAII释放 |
| Linux | dbus-send调用org.freedesktop.FileManager1.ShowItems，URI逐字节百分号编码；失败降级xdg-open父目录 |
| Web／Remote | 默认无本机定位能力，隐藏入口；不把IndexedDB／OPFS映射为OS路径 |

进程启动在后台有界等待，非零退出和缺少程序明确报告。Linux编码包含逗号、引号、空格及
非UTF-8字节，保证dbus-send只收到一个URI。Windows不拼explorer命令行，避免逗号参数歧义。
官方接口依据：[Windows Shell选中](https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shopenfolderandselectitems)、
[freedesktop文件管理器接口](https://wiki.freedesktop.org/www/Specifications/file-manager-interface/)。

## 验证

相关回归覆盖 Tiles／List 实际右键目标、节点与当前目录、只读、多选保持、generation／epoch
退休、授权与 main 权限独立、路径存在／类型／符号链接、Unicode 和空格参数、Linux 选中与降级。
定位测试也检查逻辑资源的目标工程包、提示和定位前后的 HEAD、dirty、history。
测试入口为 eui_components 的 project_browser、cell_project 的 local_root、cell_editor 的 file_manager。

2026-10-14 的历史工作包证据保存在`/Volumes/App/codex/Cell-project-browser-reveal-20261014/`。
Native真实菜单与Finder选中、Windows／Linux实机、Web运行各自记录，不以编译或模拟启动器
替代平台验收。

2026-10-14验证结果：Project Browser 68项、cell_project 201项、eui_project 5项、
Controller／Native Host 6项，共280项通过。Native构建、严格Clippy、wasm32检查、
格式、依赖边界与635份Markdown检查通过；wasm32保留两项既有App告警。

macOS用正式EngineLesson工程的只读Session验收：右键Main.scene可见Show in Finder，
点击后Finder的Content窗口选中`/Volumes/App/Cell Projects/EngineLesson.cell/Content/Main.scene`，
Cell显示定位成功。第一次点击遇到预览读取占用Session而失败；加入有界Busy读取重试后，
重新构建并在同一目标上通过。证据为`show-in-finder-retry-menu.png`、
`finder-selected-main-scene.png`和对应AX文本。工程HEAD仍为PR51、
`projectcommit:01a13980-1dd2-75d1-a4e5-efa4836e2beb`，本轮没有作品写入。
Windows／Linux适配有源码审查与相关路径／参数回归，尚未实机验证；Web完成编译检查，
本轮未做浏览器运行验收。
