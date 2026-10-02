# 项目设置首版验收

基线 `main@84df3c7716fa2a604cb95afd384874af568d5f2a`。本版仅实现基本信息和项目入口，
通过工作区页签编辑，确认后一次 Project Command 同步 `project.json`。
按用户最新范围，以新建项目和当前格式为准，旧工程兼容不作为支持承诺或扩展任务。

## 结果

| 层次 | 本次结果 | 证据 |
| --- | --- | --- |
| 编译 | Native 构建、wasm32 检查通过 | [Native](native-build.log)、[Web](wasm-check.log) |
| 项目与数据 | db / cell_project / cell_icons 共 383 通过、1 忽略 | [完整日志](domain-all.log) |
| 编辑器 | 初次全量 622 通过、2 失败、23 忽略；两处失败为默认格式改变后的旧夹具，修复后分别通过。全量未再次重复 | [初次日志](editor-all-initial.log)、[夹具一](migration-fixture-regression.log)、[夹具二](model-fixture-regression.log) |
| 设置交互回归 | 最终 10 通过，另 1 个 GPU 截图测试单独通过 | [交互](settings-ui-final.log)、[GPU](gpu-capture.log) |
| EUI 调用方 | declarative 122 通过；Project Browser 65 通过 | [EUI](eui-declarative.log)、[Browser](browser-component.log) |
| Desktop 存储 | 保存、关闭重开、手改文件接收、只读拒绝通过 | [测试](desktop-roundtrip.log) |
| 浏览器存储 | Chrome 154 中相同设置命令、Manifest 发布和会话重开通过 | [浏览器日志](web-roundtrip.log) |
| 实际桌面 | 菜单开页签、跨分类 Draft、作者/图标/主入口修改、Cmd+S、外改载入、退出重开、资源定位通过 | [操作记录](desktop-observations.json)、[重开文件](desktop-reopened-project.json) |

初次全量日志包含一个测试启动的子进程结果，因此不应直接求和所有 `test result` 行作为顶层计数。
[解析结果](test-results.json) 保留每个日志的原始结果项。

设置回归包含只读/过期来源拒绝、其他作者文档保留、查询 Busy 分阶段重试、连续外改令牌失效后恢复。
核心回归包含一次修订、Undo/Redo、完整身份、main 权限和发布故障恢复；独立审查复核权限漏口已关闭。

## 画面

以下 PNG 来自真实 Cell Editor Workbench 的 Metal 离屏渲染，1600 × 1000；为便于检查设置布局，
隐藏了侧栏与底部面板。它们不是 Image Gen 效果图，也不冒充窗口截图。
实际桌面窗口另通过 CUA 操作与截图观察，字段、导航和固定保存栏可见，长页可滚动。

![基本信息](basic.png)

![项目入口](entry.png)

## 命令与限制

运行了 `cargo test --locked -p db -p cell_project -p cell_icons`、
`cargo test --locked -p cell_editor --lib`、设置专项测试、两项失败夹具的独立复测、
EUI declarative / Project Browser 专项，以及
`cargo check --locked -p cell_editor --target wasm32-unknown-unknown`。
浏览器测试使用锁定的 wasm-bindgen-test-runner 0.2.128 和匹配 Chrome 154 的 ChromeDriver。
没有改动 Cargo.lock 或工具链。

桌面验收包位于 `/Volumes/App/cell_temp/project-settings-qa/Cell Editor.app`，使用隔离临时工程；
用户原先运行的 UI QA 实例保持原状。生成记录见[打包日志](package.log)。
Web 设置页本身尚未手工操作；Remote 设置端口明确不支持。
本次不为旧工程追加兼容适配，也不将已有的通用迁移路径作为产品兼容承诺。

## 入口名称显示修正

用户指出根目录入口名称重复。已将候选标签从“名称 · 完整相对路径”改为根目录仅显示名称，
子目录资源显示“名称 · 所在目录”；下方继续显示完整路径。三个入口类型的根目录标签断言通过，
更新后的实际 GPU 图见上方项目入口截图。[回归](label-regression.log)、[构建](label-build.log)、
[GPU](label-capture.log)、[更新包](label-package.log)均通过。
验收包已原子更新；当前运行实例有用户未保存的入口 Draft，因此保留该进程，未强制重启。
