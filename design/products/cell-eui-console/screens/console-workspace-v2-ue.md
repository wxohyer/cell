# Cell EUI Console 工作台 v2（UE 风格）

状态：implemented

## 设计目标

以 Unreal Editor 的 Output Log 工作区为视觉参照，不复制其完整编辑器功能。Console
仍是 `cell_console::ConsoleSession` 的 EUI 前端，命令注册、权限、执行与敏感数据处理继续
由 Core 控制层负责。

## 与 v1 的异同

### 保留

- 深色开发工具定位、三栏信息架构和底部命令输入。
- 左侧会话与命名空间、中间日志、右侧变量详情。
- 蓝色作为焦点、选中和执行状态的唯一主强调色。

### 调整

- 58 px 品牌标题改为 24 px 菜单栏和 38 px 工具栏，强化桌面编辑器层级。
- 大圆角卡片改为 Dock 页签、1 px 分隔线和 2 px 控件圆角。
- 日志由彩色整行底色改为中性底色，仅用文字颜色表达 `CMD/OK/TASK/ERR/INFO`。
- 日志行高从 31 px 收紧到 20 px，命令区从 184 px 收紧到 100 px。
- 搜索框进入各面板工具区；状态信息进入 22 px 底栏。

## 布局

| 区域 | 尺寸 | 内容 |
| --- | ---: | --- |
| 菜单栏 | 24 px | File / Edit / Window / Tools / Help，项目名靠右 |
| 主工具栏 | 38 px | Console 标识、运行目标、清空操作 |
| Dock 页签 | 28 px | Console Variables / Output Log / Details |
| 左栏 | 224–232 px | Session、命名空间搜索与树 |
| 右栏 | 300–320 px | Inspector / Details |
| 命令区 | 100 px | 常驻命令输入与最近补全 |
| Console Popup | 860 × 190 px | 快捷命令输入、补全、执行与模态遮罩 |
| 状态栏 | 22 px | 连接、输出上限、平台与快捷键 |

## 视觉令牌

- `editor.base`: `#121212`
- `editor.menu`: `#151515`
- `editor.toolbar`: `#202020`
- `editor.panel`: `#1B1B1B`
- `editor.field`: `#111111`
- `editor.border`: `#343434`
- `editor.text`: `#D2D2D2`
- `editor.muted`: `#8D8D8D`
- `editor.accent`: `#168BD2`
- 控件圆角：2 px；面板圆角：0 px；分隔线：1 px。

## 交互验收

- 输出区滚轮和滚动条拖动均可到达首尾。
- 每条输出保持单行排版，不与相邻行重叠。
- Output Log 支持鼠标拖选、`Command/Ctrl+A` 全选过滤结果与 `Command/Ctrl+C` 系统剪贴板复制。
- `~` / <code>`</code> 打开或关闭模态 Console Popup，打开后自动聚焦命令输入。
- `Esc` 或点击 Popup 外部遮罩关闭，背景控件不响应被遮罩的指针事件。
- 快捷键本身不写入命令文本，Popup 与底部命令栏共享文本和补全选择。
- `render.force_wireframe true` 进入 EUI 线框绘制，`false` 恢复填充绘制。
- `Enter` 执行、`Tab` 补全、上下键历史与建议列表保持原行为。
