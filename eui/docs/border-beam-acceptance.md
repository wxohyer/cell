# BorderBeam 本轮验收（2026-10-26）

状态：实现、自动测试、构建与代表性 Web 实际验收已完成；Native 显示/动画/交互取得用户人工通过回执。
全库文档门有两条已核实的历史断链，单独保留，不冒充通过。
开始基线 `1b1542f7c30bfca7bc3f8160b80cd678eb40b0b6`，
工作区干净，分支 `cell_app`。本轮生成物统一位于
`/Volumes/App/codex/eui-border-beam-20261026`，缓存复用
`/Volumes/App/codex/cell-player/target`，使用仓库 Rust 1.99.0 与现有锁定依赖。

实现合同见[BorderBeam](border-beam.md)，官方参考及证据分类见
[对照记录](border-beam-reference.md)。自动检查、编译、运行与视觉分门记录；
不从源码或成功构建推断运行通过。

## 自动检查与构建

独立测试 agent 执行 Cargo、构建与运行检查，实现 agent 不以自己的编译代替独立验收。
环境检查通过，LFS 实体化、Native / wasm 目标及 Rust 1.99.0 均已核对。

| 门禁 | 结果 | 原始日志 |
| --- | --- | --- |
| `cargo test --locked -p eui -p ui_showcase -p cell_ui_eui` | 1389 通过、0 失败、10 忽略 | `affected-tests.log` |
| 最终 BorderBeam 消费方与声明式回归 | 11 + 6 通过 | `focused-final.log` |
| UI Editor 新作者回归 | 3 通过 | `editor-author-tests.log` |
| 最后 Showcase 尺寸回归 | 1 通过；1200 → 1600 → 1200，16 个样本和内容身份/包含关系 | `showcase-resize-final.log` |
| Native 最终增量构建 | 通过 | `native-build-final.log` |
| 三包 wasm 检查 | 通过 | `wasm-check-final.log` |
| Rust 格式化 / diff 空白检查 | 通过 | `fmt-final.log` / `diff-final.log` |
| 全库文档检查 | 两条基线历史断链；本轮链接未报错 | `docs-final.log` / `docs-baseline-evidence.json` |

完整受影响包检查已覆盖核心 4 项私有几何回归、Showcase 3 项新回归、
UI lowering 2 项新回归。最后仅增加极小 `size` 的实际停帧条件与独立回归，
随后补跑最终 17 项针对门、wasm 与 Native 增量构建；不将旧构建冒充最后源码产物。
最终另补一项完整 Showcase 多次调整窗口尺寸回归，不重复叠加到前述全包总数。
10 项忽略沿用现有字体、故障注入和专项性能门及 Showcase 全页 CPU 走查，
不是本轮新增 BorderBeam 用例失败或跳过；没有因增加功能删除原有专项测试。

回归覆盖配置原子拒绝、渐变数量/顺序/有限数预算、单内容基数、无 Action / Value、
子控件真实点击一次、原有内容身份、Host 字段跨主题保留、渐变字段与非法颜色拒绝、
文档 Rust / XML 示例、真实 Frame 圆角及动态边缘继承、多条相位与整圈时长、解析弧长、
极小方形交点、大方形对边覆盖、最大配置的有界有限网格、outset 0 裁剪、减少动态、
透明色与退化边框停帧、隐藏祖先、视口离开/重入及稳定网格 Arc 复用。

## 修复时保留的反例

- 新标签使注册表数目由 58 变为 59；旧计数断言先失败，更新计数并新增
  Single 子内容、无绑定和无事件断言，未删除确定性 schema 检查。
- 空 Label 的固有尺寸不能决定父级明确分配的流光区域。独立对边测试发现
  非 Frame outline 误用内容边界；修正后又定位到 Legacy `arrange → layout`
  二次测量收缩。最终让装饰容器保留分配矩形，与 FrameContainer 合同一致，
  同时保留原 SizeBox 反例与正式 Slot 回归；原始诊断见 `geometry-debug.log`。
- Frame 自己不消费 CSS 宽高。演示把明确 SizeBox 放在 Frame 内部，保留 Frame 为
  BorderBeam 的直接子根，避免圆角继承样例实际没有尺寸或被额外容器隔断。
- 文档 Frame 圆角采用正式 `corner-radius`；测试除可构建外还检查真实 Frame 配置，
  不能用忽略未知字段后的 build 成功冒充圆角正确。

## 作者路径边界

通过 `UiAuthorCommandPlan::properties_set → UiProjectAdapter::apply_action` 一次设置
count / duration / size，检查完整正反 Diff、节点和子内容身份、版本前置条件、
迟到 revision 拒绝、非法 count 17 整批不变及 encode/decode 重开。
这是正式领域 Adapter 与 codec 的证据，不是 ProjectSession 磁盘保存、Undo 全链路或
Editor GUI 作者验收。本轮未新增持久格式、作品 writer 或平台业务分支。

## Native 实际运行

最终程序为证据根 `CellBorderBeam.app`，bundle ID 为
`dev.cell.borderbeam.qa.20261026`，使用 `UI_SHOWCASE_PAGE=border-beam` 直达独立页。
Native 构建、签名和 `open -n` 成功，最终小尺寸停帧修正后已替换并重新签名打开。
电脑工具 `getApp` 的 20 秒参数未形成硬超时，调用约 361 秒后由总控中断。
未取得 Native AX 或截图，不把该调用当作显示、交互、焦点或帧率验收。
用户对实际 Native 流光沿圆角移动、内部按钮与输入、Dark / Light 后内容保留、
全部停止与减少动态隐藏的人工问题明确回复：**“显示、动画和交互均正常”**。
这条独立人工回执计为 Native 代表性显示/交互验收；不冒充电脑工具自动点击、AX 或 Native 截图证据。

最终 Native 可执行文件 SHA-256 为
`8569f9e2d7ad3a4c6f2c767a471cf7721edb0c9e0d2715b86b5d3f65093bb2aa`。
只读进程记录中，21262 为初始缓存可执行文件，21429 为早期应用实例，22089 为最后应用实例；
在人工验收问题发出后未擅自关闭可能正被操作的窗口。不把任意同名窗口当作最后进程的证据。

## 浏览器实际运行与视觉

本地正式 Trunk 产物从 `http://127.0.0.1:18128/` 提供，使用 Playwright 驱动真实浏览器。
Canvas 没有控件 DOM / AX，观察与输入使用截图、可见坐标和标准键盘，不读取隐藏应用状态。
最终 Wasm 为 `ui_showcase-e82d1cd15452010a_bg.wasm`，SHA-256 为
`168811fdb4ad6cce7cdd792f5be4f6f16fae79f89c877c35bc60950c24719b7d`。
构建首次受环境 `NO_COLOR=1` 的布尔解析影响，改为 `NO_COLOR=true` 后成功，没有改依赖。

已完成的代表性真实操作：

1. 进入“边框流光”页，1200 × 942 与 1600 × 1000 画布实际显示。
2. 内部 TextInput 键入 `BorderBeam QA retained 123`，内部 Button 点击后计数为 1。
3. 切换到 Light 后输入及点击计数保留；首次紧随点击截图仍是旧帧，等待真实下一帧后才确认主题变化。
4. 用 InputNumber 改为 count 3、size 160、line-width 4，参数读数与实际边框对应。
5. 全部启动后两时点截图显示流光位置变化，不把单张静态高亮当作动画证据。
6. 全部停止后状态显示停用、流光消失；恢复轻量展示后悬停卡移入显示、移出隐藏。
7. 开启共享减少动态后读数与隐藏效果对应，输入和点击数保持。
8. 滚动查看 1 / 2 / 3 束、两组渐变、尺寸、线宽 2 / 4、圆角 24、outset 0 和直角样本。

归档截图位于证据根：

| 文件 | 可支持的观察 |
| --- | --- |
| `web-beam-initial.png` / `web-wide.png` | 窄/宽视口与内容布局 |
| `web-child-input-click.png` | 真实输入与内部按钮计数 |
| `web-config-active-a.png` / `web-config-active-b.png` | 3 束、size 160、线宽 4 与位移 |
| `web-stopped-confirmed.png` | 明确停用后的状态与画面 |
| `web-hover-visible.png` / `web-hover-hidden.png` | 进出悬停卡的出现与隐藏 |
| `web-reduced.png` | 减少动态开启且流光隐藏 |
| `web-geometry-samples.png` | 多束、渐变、速度/尺寸/线宽、圆角与裁剪样本 |

浏览器控制台仅观察到现有 preload integrity 提示及本地静态服务 favicon 404，
没有据此修改无关资源，也不把这两个资源提示描述成运行控件失败。
窗口工具耗时、截图差异和 CPU 单测时间都不作为 FPS、GPU 时间或内存占用结论。

## 保留项与交付范围

全库 `check_docs.py` 的两条失败均来自未修改的历史证据，HEAD 对应行与工作区相同，
引用的 ca75 旧工作树文件不存在：

- `docs/development/evidence/pathtrace-rt4k-2026-10-07/navigation-review.md:23`
  → `arena/raytrace/src/navigation_diagnostics.rs` 的旧绝对路径。
- `docs/development/evidence/pathtrace-rt4n-2026-10-07/candidate-review.md:38`
  → `arena/raytrace/src/cpu_budget.rs` 的旧绝对路径。

本轮新增/更新的文档链接未报错，不顺带改写历史路径、渲染代码或既有证据。
本版是正式类库能力与 QA 构建，不是发行安装包、公证、全平台可访问性或性能基准交付。
最终格式化与新增尺寸测试属于排版/测试变化，窗口和浏览器的运行逻辑未再改动；
产物身份及构建时源码指纹保留在 `identity.json`，不能把最后提交后的字节称为重新构建的发行产物。
