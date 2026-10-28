# 蓝图节点库与文档刷新解耦

2026-10-29，用户反馈：移动蓝图节点时，左侧节点库跟随刷新并闪动。
开始基线为 `16451bc1`；期间主分支合入其它工作至 `4d8c9b0f`，保留该提交，
实际验证以合入后的主分支加本修复为准。

## 原因

节点库不是每次都重建目录。原 `set_context` 把文档 revision、几何租约、可写状态
和绘制失效绑定；`set_operation_availability` 又比较整个能力对象，包括文档来源、
Undo/Redo 和属性等与目录无关的操作。能力变化一律触发布局。

移动确认期间发生 Busy→能力核对→可用，节点库把暂态原因画成提示栏，列表顶部
在 44 与 68 之间切换，并短暂改变行颜色，因此出现闪动和位置跳动。

## 修复边界

- `BlueprintAvailability.pending` 显式表达处理中／来源核对阶段；`reason()` 在此阶段
  始终拒绝操作，即使仍保留 enabled map。未按中文错误文字猜测暂态。
- 节点库另外保存 `PaletteAppearance`，只投影稳定的节点创建、函数库调用创建能力
  和原因。暂态保留上次外观；revision、相机几何及无关操作变化不请求节点库重绘。
  实际无文档、只读、权限拒绝、终态错误和创建能力变化继续及时更新显示。
- 原严格 context／geometry／writable／availability 与 generation 保留，任何相关
  变化仍清除旧 drop 和预览；新的点击与拖放读取最新来源。稳定外观不是授权源，
  不沿用旧 context 提交，不跳过 Host 同步或领域验证。
- 提示条是否占位变化才请求布局；仅颜色或文字变化请求绘制。真实目录与搜索变化
  保留原重建路径，主题、焦点和指针反馈继续由 EUI 处理。

不改变作品 Command、ProjectSession、保存、撤销重做或作者正文。

## 验证

自动化使用 Sol 轻度，ComputerUse 使用 Terra 高。
运行生成物位于 `/Volumes/App/codex/blueprint-palette-refresh-2026-10-29`，
构建缓存复用 `/Volumes/App/codex/cell-runtime/native-target`，Cargo 使用 `--locked`。

不把全画布移动应有的帧重绘误计为节点库失效。独立节点库 UiScene 直接核对
零布局、零 Mesh 重建及缓存身份，旧拖放拒绝而最新来源可创建；实际 Product
Provider 回归通过真实指针 press→move→release 和暂停 writer，固定 Pending
及 Ready 两个阶段检查独立节点库缓存，确认作者位置正确且修订仅增加一次。

| 自动门禁 | 结果及任务 logs 中的日志 |
| --- | --- |
| 最终 Palette 定向 | 20/20，`frontend-final.log` |
| 前端库 | 317 通过、2 个既有 ignored、显式排除已确认颜色旧失败 1，`frontend-full.log` |
| author member 集成 | 4/4，同上 |
| 新 Product Move | 1/1，`app-move.log` |
| 第三版 UI／第四版属性 | 7/7、5/5，`app-v3.log`、`app-v4.log` |
| 受影响 Host 能力／原 Accepted Move | 4/4、1/1，`app-capabilities.log`、`app-accepted-move.log` |
| wasm App＋frontend | 通过，`wasm.log` |
| LFS、格式、文档、依赖和差异检查 | 通过，`environment.log`、`fmt.log`、`docs.log`、`dependencies.log` |

额外运行的 `organization_canvas` 为 20 通过、1 失败；
`formal_context::gui_group_extract_and_scoped_layout_are_real_project_transactions`
在测试第 69 行建立项目的 CreateAsset 阶段期望 Applied、实际 Unsupported，尚未
构建 Palette。原始错误保留于 `frontend-full.log`，未修无关前态、未计通过，也未
为使结果变绿新增忽略项。本轮不宣称全前端所有整合或全工作区全量通过。

## Native 实际验收

正式脚本构建的独立包位于任务 `apps/Cell Editor.app`，Bundle ID 为
`dev.cell.blueprint.palettestable.20261029`，strict codesign 通过，主程序 SHA-256：
`ac2aa9c2dd4cc73111a369ca05d5271f248c76c607bb3b2901f34f8295a2605e`。

实际新建 `PaletteRefreshQA.cell` 和蓝图，添加 Branch、Print String，展开数据并
滚动，连续移动 Event BeginPlay。在松开后及自动保存状态下，可观察到的列表位置、
颜色和展开内容保持稳定。`float` 搜索在两次移动后保留，点击结果新增 Float 成功，
共 4 节点；清除搜索后数据仍展开，再滚动、移动，条目及位置保持。

Cmd+S 保存为 Clean，Cmd+Q 正常退出，按精确验收包路径检查无残留进程，未操作
用户原有 dev app。自包含记录在任务 `native-acceptance.md`；截图只存在于 CUA
工具会话，未保存 PNG。CUA drag 是完整动作，截图在松开后采集，不能据此断言
拖动中每帧或亚帧无闪；逐状态无关失效由上述自动回归核对。Native 只读、冷重开
及真实 Web 浏览器本轮未执行，不扩称通过。
