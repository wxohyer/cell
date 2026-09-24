# 图标产品接入与验收

日期：2026-09-07。基线：`70a3b9d`，分支：`codex/icon-resource-management`。
本记录承接[首批验证](icon-resource-management-validation.md)，记录产品迁移后的当前状态。

> 以下 Workbench 测试命令和结果是 2026-09-07 的历史记录；对应的三个独立包现已移除。

## 本批交付

| 边界 | 结果 |
| --- | --- |
| 正式资源包 | 51 个正式 SVG，3 个测试资源；清单是唯一目录权威 |
| 产品 XML | Cell Editor 与三个领域 Workbench 共 22 处内嵌路径改为 `icon-ref` |
| 项目浏览器 | 项目根节点和拖动预览不再重复解析 SVG；九个工具栏操作均使用注册资源 |
| Menu | 水平、垂直、子菜单和弹层支持 `IconRef`；图标、快捷键和间距进入测量；准备阶段仅请求可见内容 |
| Collapse | 标题支持 `IconRef`；切换旧 SVG、清空引用会重算槽位；保留内容 Widget 和展开箭头 |
| 声明式 | MenuItem、SubMenu、CollapseItem 支持 `icon-ref`；非法引用、混合来源及不支持的 item 绑定明确报错 |
| 维护检查 | 生成器校验静态引用；四个已迁移产品 XML 不允许重新出现 `icon-path`；目录计数跟随包内容 |
| 验证入口 | Icon Lab 新增真实 Menu / Collapse，包含 Symbolic SVG、Original SVG、PNG、禁用项和可保留输入 |

新增七份源中，编辑器结构、用户和属性直接提取原有路径，前进、后退、向上和刷新替代字体字符。
已有设置与项目身份图标复用包内来源。文件夹与三类场景的 16/20/32/48 光学变体来自前一提交，
本批保留它们。应用品牌图标、Canvas 矢量、math Mesh 与三维资源体系未扩大修改。

## 自动化与构建

使用锁定 Rust 1.90.0 / Cargo.lock；环境检查确认 LFS 字体和受跟踪资源已实体化。

- Menu 9、Collapse 8、声明式 builder 59 项定向回归通过。
- Icon Lab 9 项回归通过，含滚动后末尾按钮、首次拖动、弹层、深浅主题和折叠输入身份保留。
- 整合测试、全工作区接口检查、三个 Arena 的 wasm 检查与最终构建结果见本页下方最终检查记录。
- 新增资源逐个覆盖 16/20/24/32/48 × DPR 1/2 光栅输出检查。

## 实际运行与视觉

原生应用从本轮源码构建，临时项目为 `/tmp/cell-icon-followup/IconAcceptance.cell`。
操作经真实菜单、输入、指针和页面完成，没有改写用户已有项目。

| 入口 | 实际验证 |
| --- | --- |
| macOS Cell Editor | 创建项目、蓝图、UI、Scene；目录切换；Tiles/List；选中着色；项目面板最大化与还原 |
| macOS Icon Lab | 51+3 目录、真实 DPR 2；明暗主题；滚动后的菜单弹层；原色 SVG、PNG、禁用图标；Collapse 收起再展开且输入 `图标验收-保留` 仍在 |
| Web Cell Editor | 完整启动进入首帧；工作台图标；文件菜单图标与快捷键；由菜单创建独立 `IconAcceptance-Web` 项目并显示资源目录 |
| Web Icon Lab | 16/20/24/32 规格切换，32 逻辑像素在 DPR 2 采样为 64 像素；新控件在滚动容器内显示；菜单展开、禁用项、选择和 Escape；明暗主题下 Symbolic 着色与 Original 保色 |

原生视觉证据：

- [UI / Scene 大图标](evidence/icon-followup-2026-09-07/native-scene-ui-tiles.jpg)
- [小尺寸列表与选中](evidence/icon-followup-2026-09-07/native-list-selected.jpg)
- [原生注册目录](evidence/icon-followup-2026-09-07/native-catalog-dark.jpg)
- [浅色菜单弹层](evidence/icon-followup-2026-09-07/native-menu-light.jpg)
- [折叠、展开和换主题后保留输入](evidence/icon-followup-2026-09-07/native-collapse-preserved.jpg)

Web 视觉证据：

- [最终 51+3 目录](evidence/icon-followup-2026-09-07/web-catalog-final.png)
- [32 像素浅色规格](evidence/icon-followup-2026-09-07/web-catalog-32-light.png)
- [Web 项目创建结果](evidence/icon-followup-2026-09-07/web-editor-project.png)
- [正式编辑器文件菜单](evidence/icon-followup-2026-09-07/web-editor-menu.png)
- [深色控件弹层](evidence/icon-followup-2026-09-07/web-menu-dark.png)
- [浅色控件弹层](evidence/icon-followup-2026-09-07/web-menu-light.png)

部分原生截图采集于移除侧栏旧计数文案之前；目录正文已显示实际 51+3。最终侧栏统一显示“图标资源”，
资源数量由注册目录计算，不再维护第二份固定数字。
最终原生包位于 `/tmp/cell-icon-followup/final/`，源码二进制与本机签名后的摘要见
[生成物记录](evidence/icon-followup-2026-09-07/native-artifacts.json)。
Showcase 是宽桌面验证工具；1100 CSS 宽度低于宿主最小逻辑宽度 1180，会裁切并出现横向滚动，
本轮没有重做整页响应式布局。

## DPR 连续模拟结论

本轮未改动 DPR 宿主或增加轮询。固定 1710×952 CSS 的 Showcase，CDP 2→1 正常同步，
继续 1→1.25 时 DOM DPR 已改变，但 canvas backing 保留 1710×952，应用仍显示 1.00。
临时诊断显示 1x 媒体查询已重绑，却没有后续 change 通知；两个 animation frame 也没有补发。
清除模拟后回到真实 DPR 2。诊断注入通过重新载入清除。

为隔离责任，另建[纯 HTML 最小复现](evidence/icon-followup-2026-09-07/dpr-probe.html)，
不含 Cell、WASM 或 winit。Chrome 152、固定 1710×896 CSS，2→1 的静态和动态查询都会通知；
1→1.25 时所有查询的 matches 读数更新，但静态、动态重绑以及 legacy addListener 都没有通知。
采样按钮仅读取状态，不修改 CSS 或画布。证据：
[应用通知跟踪](evidence/icon-followup-2026-09-07/web-dpr-notification.json)、
[独立复现完整记录](evidence/icon-followup-2026-09-07/dpr-probe-result.json)。

因此该现象可以在当前浏览器模拟环境中独立复现，不能据此认定 Cell 图标缓存故障。
**连续 CDP 模拟没有通过**；它作为独立环境限制保留，不再以缺乏定位的应用问题记录。
真实跨屏 1x/非整数倍率仍未验收，不能用 CDP 或本机 2x 屏幕替代。

锁定 winit 的重新 observe 路径没有保留初始 device-pixel box 选项，属于另一个源码疑点；
本次失败发生在媒体查询 change 之前，没有证据支持将该疑点作为本次根因修补。

## 剩余入口与边界

| 保留项 | 原因与后续条件 |
| --- | --- |
| 旧 Icon/SVG API 及兼容测试 | 对外兼容入口；不因产品路径迁移删除测试 |
| Tree/Collapse 展开箭头、边框、分隔符、滚动条 | 程序几何，属于控件行为 |
| ProjectExplorer 的 Prefab/Code/Model 等字符标识、状态 badge | 尚无已确认的对应图形资源；保留语义，后续按设计入包再迁移 |
| Windows 实际窗口、真实跨屏倍率 | 当前设备未运行，不记为通过 |
| 图集槽位回收 | CPU LRU 不释放 GPU 图集槽位；容量上限与诊断仍有效 |
| 完整 SVG 与画布三角网格 | 独立后续工作，不扩大本批格式支持范围 |

## 新增图标的日常流程

1. 将 SVG/PNG 放进 `icons/packs/cell/assets/<category>/`，记录真实来源与许可证。
2. 在 manifest 注册稳定 key、分类、标签、颜色模式、默认逻辑尺寸；需要光学变体时明确列出对应尺寸源。
3. 执行 `python3 scripts/generate_icons.py`；Rust 使用生成常量，XML 使用同一个 `icon-ref`。
4. 执行生成器 `--check` 和 `cargo test --locked -p cell_icons --features builtin,test-fixtures`。
5. 在 Icon Lab 检查小尺寸、明暗主题与目标控件，再在实际产品入口确认；无需在业务代码中嵌入路径。

## 最终检查记录

| 检查 | 最终结果与证据 |
| --- | --- |
| `cargo test --locked -p cell_icons --features builtin,test-fixtures -p eui -p eui_components -p cell_editor -p cell_blueprint_workbench -p cell_ui_workbench -p cell_scene_workbench` | [702 通过、0 失败、2 个手动性能用例忽略](evidence/icon-followup-2026-09-07/tests.txt)，退出 0 |
| `cargo check --locked --workspace --all-targets` | [通过](evidence/icon-followup-2026-09-07/workspace-check.txt) |
| 三个领域 Workbench `--target wasm32-unknown-unknown` 检查 | [通过](evidence/icon-followup-2026-09-07/arena-wasm.txt) |
| Cell Editor / ui_showcase 最终原生构建 | [通过](evidence/icon-followup-2026-09-07/final-native-build.txt) |
| 最终嵌入资源用例 | [3 通过](evidence/icon-followup-2026-09-07/embedded-final.txt)，目录数量已去除固定值 |
| 生成器与静态引用门禁 | [通过](evidence/icon-followup-2026-09-07/generator-check.txt)，[Python 5 项测试通过](evidence/icon-followup-2026-09-07/generator-tests.txt) |
| 依赖边界检查、fmt、文档链接、diff 空白检查 | 通过；文档检查 198 份 Markdown |

两端 Web 均完成 Trunk 构建和真实首帧。验收结束时两个页面的 warn/error 日志为空，
所有临时 DPI/视口覆盖已清除，Showcase 恢复真实 DPR 2（3420×1904 backing）且无诊断注入。
最终 `cargo test --locked -p ui_showcase --lib icon_lab::tests -- --nocapture`
[9 项通过、0 失败](evidence/icon-followup-2026-09-07/icon-lab-final.txt)，退出 0。
Web 构建记录：[Cell Editor](evidence/icon-followup-2026-09-07/editor-web.txt)、
[Showcase](evidence/icon-followup-2026-09-07/showcase-web.txt)。
# Icon resource management follow-up

> 下方命令与结果是 2026-09-07 的历史验收记录；其中提到的三个 Editor Workbench 包已移除。
