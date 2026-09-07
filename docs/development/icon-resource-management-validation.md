# 图标资源管理首期验证记录

日期：2026-09-07。分支：`codex/icon-resource-management`。
源码基线：`bbe9d6c8dab29c7869f1abbe3824dfdc0d9e7f8d`。

本文保留首批交付时的实际验证。后续 51 个资源、产品迁移、原生验收与 DPR 独立复现见
[图标产品接入验收](icon-resource-management-followup.md)。以下未关闭项按首批当时状态保留。

本文记录本次实际验证，配合[实施方案](icon-resource-management-plan.md)与
[ADR-0025](../adr/0025-icon-resources.md)阅读。代码已交付，Web 主流程可验收；
原生 macOS 和连续无尺寸变化的 DPR 模拟仍有下述未关闭项。

## 交付范围

- 独立 `cell_icons`：清单、稳定引用、分类检索、原子注册/替换、SVG/PNG、尺寸变体、CPU 缓存与预算。
- 40 个原共享 SVG 按分类迁入正式包，逐个字节与基线相同；另有 3 个明确标识的测试资源。
- EUI 绘制前准备、受检图片图集、DPI/版本失效与后备图形；Icon、Tree、Tab、Activity 及 Workbench 传递。
- 声明式 `icon-ref` 与动态 Icon 绑定；Showcase 的“图标资源 · 40 + 3”目录、预览和真实控件验证。

本轮保留旧字形/直接 SVG API。没有迁移全部业务 Menu/Collapse/Project Browser，没有实现
画布 SVG 网格化、math Mesh 迁移或三维资源系统。图标管理使用独立 crate，验证入口复用现有应用。

## 自动化与构建

环境检查确认 Git LFS 字体已实体化，使用仓库锁定的 Rust 1.90.0 和 Cargo.lock；
没有顺带升级既有第三方版本。整合结果与 UI 修复后的增量复验分列如下。

| 检查 | 实际结果 |
| --- | --- |
| `python3 scripts/check_environment.py` | 通过 |
| `cargo test --locked -p cell_icons -p eui -p eui_components -p ui_showcase -p eui_winit` | 整合复验 677 通过、0 失败、2 个手动性能用例忽略 |
| `cargo test --locked -p eui_components -p ui_showcase -p eui_winit` | 主题与 DPR 宿主修复后复验 207 通过、0 失败 |
| `cargo test --locked -p ui_showcase icon_lab::tests -- --nocapture` | 最后修复验证页首次 hover 状态同步后，8 项通过；红日志精确复现修复前 Primary 意外收起 |
| `cargo check --locked --workspace --all-targets` | 主题与 DPR 修复后通过 |
| `cargo check --locked -p cell_icons -p eui --target wasm32-unknown-unknown` | 通过 |
| `cargo build --locked -p ui_showcase` | macOS 二进制构建通过；不代表桌面视觉验收 |
| `trunk serve --locked --address 127.0.0.1 --port 8097` | 完整 wasm 构建、HTTP 200、浏览器实际首帧与交互通过；启动时局部移除不兼容的 `NO_COLOR=1` |
| 生成器检查、Python 5 项测试、fmt、docs、依赖政策检查 | 通过；docs 检查 195 份 Markdown |

核心回归覆盖注册原子性、重复/别名/非法清单、源加载去重与预算、严格 SVG 属性值、透明 PNG、
尺寸/DPI/颜色、CPU LRU、图集 owner、容量失败与恢复、两个消费者、Retainer/Portal/快照、
动态绑定与旧 API、页面转移以及空闲停止请求。测试文件见
[资源契约](../../icons/tests/resource_contract.rs)、[嵌入包](../../icons/tests/embedded_packages.rs)、
[EUI 集成](../../eui/tests/icon_resources.rs)、[Workbench](../../eui_components/src/workbench/tests.rs)和
[Icon Lab](../../examples/eui/ui_showcase/src/icon_lab.rs)。

原始记录：[整合测试](evidence/icon-resources-2026-09-07/integration-tests.txt)、
[修复后测试](evidence/icon-resources-2026-09-07/post-gui-tests.txt)、
[首次 hover 失败摘录](evidence/icon-resources-2026-09-07/ordered-drag-red.txt)、
[首次 hover 绿日志](evidence/icon-resources-2026-09-07/ordered-drag-green.txt)、
[全工作区检查](evidence/icon-resources-2026-09-07/workspace-check.txt)、
[Web 构建](evidence/icon-resources-2026-09-07/web-build.txt)、
[原生构建](evidence/icon-resources-2026-09-07/native-build.txt)。

## 可复现性能基线

macOS aarch64，**Debug** 构建。以下是 CPU 耗时，不能解释为 Release 帧率、GPU 上传时长或输入延迟保证。

```sh
cargo run --locked -p cell_icons --features builtin --example icon_benchmark
cargo test --locked -p eui --test icon_performance -- --ignored --nocapture --test-threads=1
```

| 场景 | 中位数 | P95 | 附加结果 |
| --- | --- | --- | --- |
| 40 图标清单加载，21 轮 | 0.446 ms | 0.467 ms | 40 源文件共 12,045 字节 |
| 40 图标注册 | 5.555 ms | 5.765 ms | 解析 40 次 |
| 16/20/24/32 × DPR 1/2，共 320 冷请求 | 124.643 ms | 125.056 ms | 像素规格重合，实际光栅化 280 次 |
| 热缓存每轮 1000 请求，31 轮 | 11.726 ms | 11.915 ms | 新解析 0、新光栅化 0、合计命中 31,000 |
| 1000 个真实 Icon，240 次滚动 update | 1.103 ms | 1.150 ms | 视口 240×360，DPR 2；共用一个 SVG |
| 同场景 mesh 阶段 | 0.854 ms | 0.891 ms | 非 GPU 时间 |
| 同场景 1000 次空闲 update | 0.000541 ms | 0.000583 ms | pending=0、failures=0、needs_frame=false |

滚动场景总解析/光栅化/绑定均为 1；CPU raster 4096 字节，图标分配 4624 字节，
实际共享 atlas 容量 262144 字节。热滚动无新增解析、光栅化、图集插入或版本变化。
该场景验证重复资源复用，不代表 1000 个不同 SVG 的冷启动成本。
原始记录：[资源基线](evidence/icon-resources-2026-09-07/resource-benchmark.txt)、
[滚动基线](evidence/icon-resources-2026-09-07/scroll-benchmark.txt)。

## 实际 UI 证据

Web：Chrome，1710×952 CSS 像素，真实 DPR 2，canvas backing 3420×1904。
使用真实页面指针、键盘及剪贴板操作；右侧应用原有的通用验收标签不作为本次通过依据。

- 43 项目录可见，完整 SVG 的 circle/rect/path 均显示。
- 中文搜索“保存”得到 1/43，复制得到 `cell/actions/save`；32 px 的 XML 复制为
  `<Icon icon-ref="cell/actions/save" size="32" />`。
- 多色 SVG 与透明 PNG 显示原色，mask 随主题着色；16/20/24/32 预览槽保持逻辑大小。
- 输入 `图标验收-keep` 后，通过正式页面转移入口在 Primary、Secondary、Panel 中移动，内容与图标保留。
- 缺失 key 显示后备图形；有效 SVG→PNG 替换更新四类控件；损坏 SVG 被拒绝，修订和旧资源保留。

实际操作还确认：分类 `status` 得到 6/43；树可点击折叠、键盘展开和选择；Tab 切换后
`tab-state-保留` 输入仍在。底部刷新能显示准备后的 4 个缺失规格，热重复 1000 次新增解析/
光栅化均为 0，命中增加 1000。缺失、主动清空、重名拒绝、坏包拒绝与隔离小预算均经过真实按钮操作。

验收修复了浅色 Tab 容器、滚动浮层的绘制/命中坐标，以及 Select 重开时零宽弹出区域。
最新 Web 中分类下拉完整显示，Panel 页签能拖向 Secondary，预览与目标高亮正确，输入和图标保留。
最初底部按钮的问题在重建后未复现；新增正式 Showcase 与独立 Panel 的指针回归均通过，
未根据旧产物现象猜测修改命中逻辑。

最后一项验证页修复：程序式移走当前 Primary Activity 时，ActivityBar 会清除自身的侧栏
可见标志，随后第一次 hover 冒泡把 Primary 收起。fixture 现同步这项状态；完整 Showcase
保序输入回归覆盖 idle、hover、首次按下/拖放、预览、输入 ID 和图标保留，先红后绿。
最新 Web 已再次逐步执行首次 hover、第一次 Panel→Secondary 拖放；Primary 保持展开，
浅色背景、图标与 `图标验收-keep` 均保留。此修复不改输入核心或工作区拖动语义。

| 验收项 | 当前证据与边界 |
| --- | --- |
| A01、A02 | 40+3 实际目录、中文搜索、分类、剪贴板 key/XML；源文件逐字节保持 |
| A03、A04 | Web 深浅、选中/hover、原色 SVG、透明 PNG 与 mask；颜色/透明度和拒绝错误 Symbolic 有自动回归；禁用态没有单独人工截图 |
| A05 | 16/20/24/32 与真实 DPR 2；DPR 模拟另行记录，不代替真实 1x/非整数屏幕 |
| A06、A07 | Web 树点击/键盘、Tab 切换、Workbench 转移及实际拖放；关闭/多 Host 身份和状态由自动回归覆盖 |
| A08 | UI SVG/PNG/缺失/空值切换；声明式动态绑定、旧字形与冲突检查由自动回归覆盖 |
| A09、A10 | Web 错误/恢复/原子替换；坏 PNG、相邻修订、Portal 与快照由自动回归覆盖 |
| A11、A14 | Web 热请求 +1000；自动验证零热解析/光栅/图集版本变化与恢复空闲；未测 GPU 实际上传耗时 |
| A12、A13 | 两图集 owner/DPR、多消费者与容量恢复有自动回归；Web 极小预算使用隔离 CPU 缓存，不冒充 GPU 压测 |
| A15 | 新增测试包源/清单，生成、构建后在真实四类控件中显示；没有新增手写路径表 |

截图为实际 canvas 输出：

- [深色目录](evidence/icon-resources-2026-09-07/web-dark-catalog.png)
- [中文搜索和复制](evidence/icon-resources-2026-09-07/web-search-copy.png)
- [分类筛选](evidence/icon-resources-2026-09-07/web-category-filter.png)
- [浅色原色 SVG](evidence/icon-resources-2026-09-07/web-light-original-svg.png)
- [重复请求缓存](evidence/icon-resources-2026-09-07/web-cache-repeat.png)
- [缺失资源](evidence/icon-resources-2026-09-07/web-missing-fallback.png)
- [原子拒绝坏包](evidence/icon-resources-2026-09-07/web-rejected-replacement.png)
- [实际拖动预览](evidence/icon-resources-2026-09-07/web-drag-preview.png)
- [最终拖放结果](evidence/icon-resources-2026-09-07/web-workbench-move.png)

Web 宿主的 DPR resize 已修复：固定 1710×952 CSS 视口，从真实 DPR 2 切到模拟 1.25，
backing 为 2138×1190，16 逻辑 px 图标光栅为 20 px；回到 2 恢复 3420×1904。
独立 2→1→2 也恢复正确，DPR 1 时 backing 为 1710×952，16 px 图标光栅为 16 px。
[1.25 模拟截图](evidence/icon-resources-2026-09-07/web-dpr-1-25-emulated.png)和
[1 模拟截图](evidence/icon-resources-2026-09-07/web-dpr-1-emulated.png)明确属于浏览器模拟。

连续、保持 CSS 尺寸不变的 CDP 1→1.25 模拟曾未触发后续倍率通知：DOM DPR 与媒体查询
已更新，backing/应用标签仍保留旧值；CSS 宽度改变 1 px 后恢复，清除 override 回真实 2 也恢复。
已核对锁定 winit 会重绑 DPR 查询，因此当前证据只定位到浏览器/winit 通知链，尚不能判定
是实际多屏问题还是模拟行为。没有添加第二套监听或持续轮询掩盖该问题；此连续模拟项未关闭。
所有临时 CDP 倍率、尺寸覆盖和事件诊断均已清除。

macOS：已构建本地应用 `/tmp/cell-icon-acceptance/CellIconLab.app`，与 `target/debug/ui_showcase`
SHA-256 均为 `9b2c9474b85b33cab2cfc00e5a037c03b83f4119f3faa58d03d92e389c6dd19f`。
CUA 返回 Mac 锁定且自动解锁失败。已请求用户手动解锁；
因此尚未记录原生启动、原生交互或真实屏幕 DPI 切换通过。Windows 未运行。

## 维护和限制

新增资源只修改包文件/清单，执行 `scripts/generate_icons.py`，再用生成的 `IconRef`；
具体字段、尺寸变体、别名和包替换规则见 [cell_icons README](../../icons/README.md)。

- 当前 40 个源保持原设计，没有自动加粗或新增专用 16 px 光学变体。
- SVG 首期能力档主动拒绝文字、引用、裁剪、遮罩、滤镜等未覆盖特性；完整能力表在 crate README。
- CPU 缓存有 LRU；GPU atlas 首期不做单槽回收/重排，容量受限，频繁替换可以耗尽并显示后备图形。
- 源/缓存预算不是导入瞬时峰值内存；PNG 浮点预乘缩放的临时缓冲另有尺寸上限。
- 原生 macOS 视觉、Windows 和真实 1x/非整数 DPI 是独立验证项，不能用 wasm 编译或模拟代替。
