# 视觉设计工作区

这里保存 Cell 的视觉探索、流程图、组件稿和评审快照。内容用于设计沟通，不自动代表
已经实现的产品行为；已确认的规则应整理到 [`../docs/product/ui/`](../docs/product/ui/README.md)。

## 目录

- [设计系统](../docs/product/ui/design-system.md)：色彩、字体、间距、圆角和层级的正式规则；本目录保留视觉稿，不维护第二套值。
- [`components/`](components/README.md)：EUI 通用组件的视觉稿及完整状态。
- [`products/`](products/README.md)：具体应用的页面、流程与业务状态设计。
- [`templates/`](templates/README.md)：视觉稿说明和评审记录模板。

## 稿件状态

每份稿件必须标注下列状态之一：

1. `draft`：探索中，不应据此实现。
2. `review`：等待产品或开发评审。
3. `approved`：已经确认，可以进入实现。
4. `implemented`：已经实现，但尚未完成运行时视觉检查。
5. `verified`：已经在目标平台完成视觉和交互检查。

### 使用下拉框修改状态

在 VS Code 或 Cursor 中打开需要修改的设计 Markdown，运行任务
`设计文档：修改状态`，然后从下拉框选择新状态。任务会更新当前文件中唯一的
`- 状态：` 字段；选择结果会直接写回文件，可以正常进入 Git 评审。

也可以在终端使用同一工具：

```bash
python3 scripts/set_design_status.py design/path/to/document.md approved
```

工具只允许修改 `design/` 下的 Markdown，并拒绝缺少状态或包含多个状态字段的文件，
避免误改正文中的业务状态说明。

## 文件规则

- 目录和文件名使用 kebab-case。
- 推荐命名为 `<scope>-<state>-v<version>.<ext>`，例如
  `blueprint-editor-node-selected-v1.png`。
- 仓库优先保存便于评审的 SVG、PNG 或压缩 PDF；Figma 等外部源文件在相应 README
  中记录链接和版本，不提交无法有效审查的大型二进制历史。
- 每组视觉稿应说明目标平台、画布尺寸、稿件状态、关联规范和最后更新时间。
- 不覆盖旧的已批准快照；产生破坏性变化时提升版本号。

## 从设计到实现

```mermaid
flowchart LR
    Draft["design 视觉稿"] --> Review["设计与开发评审"]
    Review --> Spec["docs/product/ui 已确认规范"]
    Spec --> EUI["eui 令牌与通用组件"]
    EUI --> App["app/* 页面组合"]
    App --> Verify["ui_showcase 或实际应用验证"]
```

视觉稿中的颜色和尺寸进入代码前，应先成为明确的设计令牌或组件规则；应用页面不要
复制一套与 EUI 无关的通用控件样式。
