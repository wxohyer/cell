# 资源浏览器前端

`resource_browser` 把资源浏览器操作转换为宿主请求，负责目录查询范围、视图状态编解码
和可见缩略图兴趣。它不绘制另一套资源树，也不直接执行存储写入。

## 职责与边界

- 路由新建、重命名、复制、删除、导入及拖放，交回 Host 的统一 Project Command 路径。
- 选择资源与打开资源分别交给宿主，避免把单击选择与文档打开混为一个操作。
- 根据浏览位置生成目录或全量查询形状，拒绝错误来源和无效目录。
- 编解码浏览视图状态；该状态属于界面偏好，不是作品历史。
- 提交可见/近可见资产的缩略图兴趣，是否加载及优先级由资源所有者决定。

唯一 ProjectSession、命令执行、文件选择器、停靠、预览标签页及外部刷新由 Host 持有。
本包没有独立 Widget 树、作者副本、事务日志、资源加载器或存储后端。

## 功能模块与核心类型

正式入口集中在 [`src/lib.rs`](src/lib.rs)。

| 核心类型 / 函数 | 作用 |
| --- | --- |
| `BrowserProjectPort` | 宿主实现的窄端口：解析目标、执行命令、刷新、选择和打开资源 |
| `dispatch` | 将 `ProjectExplorerAction` 路由成端口调用或 `ProjectCommand` |
| `BrowserCompletion` | 命令完成后的界面收尾提示，如结束重命名；不表示命令已接受 |
| `BrowserProjection` | 描述查询范围：完整树或指定目录；`from_state` 校验浏览位置 |
| `encode_browser_state` / `decode_browser_state` | 编解码 `cell.project_browser_state`，严格核对 schema 与版本 |
| `visible_asset_interest` | 从真实浏览器的可见条目提取项目资产 ID，不启动加载任务 |

## 依赖关系

| 直接依赖 | 用途 |
| --- | --- |
| `eui_components` | 真实 `ProjectBrowser` 控件、动作和视图状态 |
| `eui_project` | 项目目录的 UI 投影及条目键转换 |
| `cell_project`、`db` | 项目命令、资源身份、目录引用和查询快照 |
| `serde`、`serde_json` | 视图状态序列化 |

本包不依赖其他前端包；资源预览与文档激活通过 Host 协作，不互相持有控制器。

## 验证入口

```bash
cargo test --locked -p resource_browser
```

修改交互还需运行 Cell Editor 的 Browser/文档集成测试，验证来源失效、
选择与打开分离，以及命令完成后界面收尾。
