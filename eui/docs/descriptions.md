# Descriptions 描述列表

Descriptions 组合显示字段名称与内容，适合详情信息。它是 `eui` 基础展示容器，
不拥有业务编辑、项目保存或历史；内容及 extra 中的真实控件仍按自身契约处理输入。

## 参考与范围

本轮于 2026-10-28 核对 [Ant Design Descriptions](https://ant.design/components/descriptions-cn/)。
下面区分官方参考事实、当前 Cell 源码起点与采用的 EUI 设计；运行和视觉结果单独记录。

| 维度 | 官方参考事实 | 开发前 Cell 源码事实 | 本次 EUI 合同 |
| --- | --- | --- | --- |
| 用途 | 多个只读字段组合 | 无独立 Descriptions 类型或工厂 | 正式容器与字段模型，保留内容 Widget |
| 方向 | horizontal / vertical | 可用通用布局自行组合 | 标签在左或在上，同一行按最大内容高度排列 |
| 表面 | 默认无边框，可加边框 | 无统一字段表面 | bordered、标签底色、分隔线与 Theme |
| 密度 | large / medium / small | 无字段专用密度 | 三尺寸与显式样式所有权 |
| 列和跨列 | 默认三列，支持 span 和 filled | 无字段自动排布 | 数量跨列、超出换行、filled 占当前余列 |
| 响应式 | 支持断点列数 | 通用布局获得父级尺寸 | 按实际分配宽度选择列数，适应嵌套面板 |
| 头部 | title 与 extra | 可组合 Label / Button | 文本标题及真实 extra 控件，不新增虚构编辑动作 |
| 编译 | 前端组件导入 | EUI 有按需编译框架 | `descriptions` 独立 feature，默认不含实现 |

不复制 ReactNode、DOM class 或浏览器媒体查询对象。响应式规则使用控件自己的 slot
宽度，而非整个窗口宽度；Rust 与声明式入口遵守同一配置校验。

## 按需启用

```toml
[dependencies]
eui = { path = "../eui", default-features = false, features = ["descriptions"] }
```

`all-widgets` 包含本控件。关闭 feature 时，模块、公开类型、工厂、专属样式和解析路径均不
编译；`WidgetFactoryRegistry::unavailable_feature("Descriptions")` 指出所需功能，不能把
项目中的节点静默删掉。同名 feature 沿共享 UI 适配、作者校验、发布、Player 和独立 Cell
运行器转发，使用说明见[按需编译](widget-features.md)。

## 声明式入口

```xml
<Descriptions title="运行信息" column="3" bordered="true">
  <DescriptionItem key="name" label="名称" text="Cell"/>
  <DescriptionItem key="target" label="平台" text="Native / Web"/>
  <DescriptionItem key="status" label="状态">
    <Badge status="success" text="Ready"/>
  </DescriptionItem>
  <DescriptionItem key="detail" label="说明" span="filled">
    <Typography text="较长内容会在分配的单元内测量并换行。"/>
  </DescriptionItem>
  <Extra><Button text="查看详情"/></Extra>
</Descriptions>
```

字段 key 非空且唯一，标签与内容分开；内容为文本快捷项或一个真实 Widget。
数值 span 保持声明的逻辑列数；需要填充当前行余列时显式使用 `filled`。横向时，
跨列主要扩展内容区域，标签区域仍以一个普通逻辑字段列测量，保持同列分隔线对齐。
Descriptions 不将 extra 的按钮激活解释成业务编辑，也不为只读字段发出 ValueChanged。
宿主通过正式子控件或所属业务 Command 处理真实操作。

## 验收口径

自动验证关注跨列排布、filled、长文重新测量、横纵与边框几何、窄宽度／零尺寸、原子拒绝、
child 身份和焦点／Action 保真、语义可读性，以及关闭／单开／全开 feature 的实际注册表。
编译、自动 Scene、Native、Web、视觉证据分别报告，不能互相替代。


## 展示与窄界面

Showcase 的 Data Display 页尾提供默认、富内容、Extra、span/filled、空列表、横纵与三尺寸
切换，以及 360 / 780 逻辑像素的容器响应式验证。搜索 `descriptions` 或“描述列表”进入页面；
Native 可设置 `UI_SHOWCASE_PAGE=descriptions`。

`cargo run --locked -p widgets --example descriptions` 运行窄窗口验收，使用同一正式工厂、
Input、Theme 与 Host；该示例包显式启用全部控件，不作为默认精简构建的证明。
窄窗口和完整 Showcase 的 Native / Web 结果分别记录。


## Rust 入口与配置边界

```rust
use eui::{DescriptionItem, DescriptionSpan, Descriptions};

let mut details = Descriptions::new();
details.set_title("运行信息").expect("valid title");
details.set_items(vec![
    DescriptionItem::text("name", "名称", "Cell"),
    DescriptionItem::text("notes", "说明", "支持换行的只读内容")
        .with_span(DescriptionSpan::Filled).expect("valid span"),
]).expect("unique keys and valid budget");
details.set_responsive_columns(vec![(0.0, 1), (480.0, 2), (720.0, 3)])
    .expect("ordered responsive rules");
```

默认横向、三列、Large、无边框且有冒号。边框或纵向形态不额外显示冒号。
响应式规则从 0 开始、严格递增，最多 16 档；列数和数值跨度为 1..64，超出当前列数的
有效跨度按整行收敛。最多 256 项，容器标题／键／标签有明确 UTF-8 预算；rich child 的内容
另由其正式控件及 Scene 预算管理。无效配置原子拒绝，静默 setter 不冒充用户编辑。

`DescriptionItem` 是保留的 row Widget，由 Descriptions 持有并配置，供字段身份、裁剪和
语义使用；不注册独立工厂。重排使用 `reorder`，保持 row 和内容控件身份。
完整 `with_style` / `style_mut` 接管样式；颜色更新只 Paint，度量或结构变化请求 Layout。

### 与作品作者格式的边界

本轮交付入口是 Rust Widget 和 EUI XML；同名 feature 转发的是构建能力。现有中立 UI
`widget links` 只表达普通 Widget 链接与 Dock 区域，尚不能表达 DescriptionItem／Extra
专用结构，因此 Descriptions 不进入当前 UI Editor 自动 Palette，也不能据本轮编译检查
宣称中立 UI 作品编辑／发布已接入。判断边界的当前源码见
[布局标签筛选](../../editor/ui/src/layout_document.rs)和[中立 UI 转换](../../ui_eui/src/lowering.rs)。
本轮没有为这一展示控件改动作品格式、Session、Command 或历史体系。


## 2026-10-28 交付与验收

实现基线为 `02c6d583`。机器可读结果见[交付凭证](evidence/descriptions-2026-10-28.json)。
自动验证使用 GPT-6.1 Sol／轻度，官方参考与实际界面验收使用 GPT-6.1 Terra／高。
所有原始生成物位于 `/Volumes/App/codex/descriptions-2026-10-28/`。

### 自动与构建

- 默认注册表 51，单开 descriptions 52，全开 62；默认不编译实现、公开类型、工厂或
  专属解析，关闭时明确提示所需 feature。
- 最终 Descriptions 单开与全开各 15 项通过，默认关闭回归 1 项通过。
- 初始完整库门：默认／单开各 889 通过、7 忽略，全开 1018 通过、7 忽略；内部视觉修复
  用定向回归与增量构建复验，没有为无关路径重复整库。
- 默认／单开／全开 Native 与 wasm 能力检查通过；共享适配器、UI 作者库、Player、Cell
  四个调用方各自单开 descriptions 编译通过；macOS 打包器 45 项测试通过。
- Showcase 产品页／工厂、sidebar、搜索路由定向通过。最终窄 Native、完整 Native
  Showcase 和 Web release 构建通过；fmt、文档与 diff 检查通过，Cargo.lock 未变。

### 实际界面与修复

独立实操发现并修正了四处布局／主题问题：横纵带框内容跨入标签区域；无 CSS 声明式
实例在 Light 中保留旧表面／标题颜色；带框跨列标签随跨度膨胀；无框跨列内容起点右移。
每项都保存了修前失败与修后回归，标签区域、内容区域、绘制分隔线与测量使用相同几何。

- 窄 Native：深浅主题、横纵／边框／冒号、三尺寸、360／780 容器响应式以及 Extra／内容
  鼠标、Tab／Space 激活均完成；最终 r3 补验跨列起点对齐。
- 正式 Web Data Display：实际子控件激活、响应式、深浅主题及横纵带框通过；最终版本
  reload 后补验无框普通项、span=2 和 filled 内容起点对齐，保留分候选证据。
- **完整 Native Showcase 正式 Data Display 已补齐**：重新绑定已运行的最终包后 AX 正常。
  Dark／Light、Large／Medium／Small、水平带框／无框、纵向带框、冒号切换、360／780、
  跨列长文、独立纵向无框与空列表示例均已检查。Extra 与内容按钮的鼠标以及
  Shift+Tab／Tab／Space 激活有实际焦点和反馈。原始报告与截图在 `computer-qa/full-native/`。

此前一次完整 Native 读取超时仅作历史记录，本次已用正式页面实操补齐；没有用窄示例
替代此门。切换过程中曾有首张即时截图局部文字尚未绘制，后续稳定帧正常，未据此判定
为可稳定复现缺陷。本记录不声称完整窗口启动性能或逐像素 Ant Design 对齐。
