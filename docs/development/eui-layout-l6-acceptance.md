# EUI 布局 L6 综合验收

日期：2026-09-09。实施基线：`bfd3dc9`；性能夹具提交 `fe3d1f4` 已保留。
状态：L6 验收完成；平台与测量范围见本文末节。
本轮修正提交：`5528330`（EUI 输入与焦点）、`119b85f`（作者操作与预览）。

验收范围依据[实施方案第 5 节](eui-layout-implementation-plan.md#5-验收矩阵)。
本轮没有升级工具链或依赖，也没有迁移用户正式工程；实际编辑使用独立验收工程。

## 本轮补齐的行为

- 正式作者界面提供复制、上下移和重设父级，继续经过同一 ProjectSession 权限、修订与历史边界。
  Grid/Dock 副本分配空单元或区域；复制名称采用全文件唯一的 `_copy` 后缀，持久身份独立。
- 作者层级和 Inspector 提供命名语义、稳定条目及键盘操作；字段激活进入同一个真实 TextInput。
  焦点重定向只能落到启用、可见、符合焦点域的保留后代；旧字段和只读请求不写入。
- 连续拖动只在开始时建立临时预览，后续原位更新 Slot，保持控件树、ID、对象地址及图集。
  任一批量失败恢复已接受的 Slot 和几何；结构变更仍明确要求重新构建。
- 修复双层滚动时平台 IME 位置漏算祖先位移的问题，失败夹具中偏差为 100px。
- 修复作者选择框和命中使用滚动前坐标的问题。作者几何包含累计位移及祖先裁剪；
  只绘制而不重排的滚动也使旧几何租约失效，静置和纯悬停则保留租约与几何映射。

## 自动检查

| 检查 | 结果 |
| --- | --- |
| 七个受影响包全部 targets | 首轮 1082 passed、3 ignored；后续补充命名及作者滚动回归后，按最终包结果合计 1084 passed |
| Cell Editor 最终全部 targets | 121 passed、1 ignored |
| ui_editor 最终全部 targets | 55 passed |
| 作者视图与预览专项 | 48 passed、1 ignored |
| workspace 全部 targets 编译 | 通过 |
| Cell Editor / Showcase wasm32 检查 | 通过 |
| Desktop scene-demo 构建 | 通过 |
| Rust 格式、文档、依赖政策、差异空白 | 通过 |
| 环境与 LFS 校验 | 全部通过；185 个对象已从本地缓存实体化，资源失败列表为空 |

三个常规忽略项为两个既有人工/release 基线与新增显式 Release 作者性能夹具。
作者性能夹具另外以 Release 显式执行并通过，不将它算进上述常规测试总数。
另有 26 个 Criterion 基准冒烟通过；新的布局采样夹具也单独以 Release 运行。

## 验收矩阵与证据

| 场景 | 可执行证据或实际结果 |
| --- | --- |
| 800×600，50%×25% | [Slot 几何测试](../../eui/src/layout/slot.rs)验证 400×150；正式 UI 百分比编辑和重开另有实际记录 |
| 右上锚定与父宽变化 | [定位容器](../../eui/src/layout/positioned.rs)验证实际 Button 矩形；前轮 Desktop/Web 锚点舞台实跑 |
| 双锚点、pivot 与 min/max | [Slot 几何测试](../../eui/src/layout/slot.rs)覆盖内偏移、限制和溢出，不做二次父尺寸钳制 |
| 600px、Gap8、等 Grow | [Linear 回归](../../eui/src/layout/linear.rs)两项各 296；首项 max120 后另一项 472 |
| Auto/Percent/长文字/无限轴 | [Linear](../../eui/src/layout/linear.rs)、[ScrollView](../../eui/src/widgets/scroll_view.rs)覆盖确定轴、换行重测与未知基准 |
| 局部工具覆盖场景 | [定位容器](../../eui/src/layout/positioned.rs)空白穿透/禁用阻断；Desktop 工具拖动与 Web 舞台实跑见[前轮记录](eui-layout-validation.md) |
| Hidden/Collapsed/disabled | [状态继承](../../eui/tests/state_inheritance.rs)、[语义动作](../../eui/tests/semantics_actions.rs)及作者隐藏来源回归；只读字段不发布动作 |
| 双层滚动、DPI、画布缩放 | [L6 综合场景](../../eui/tests/layout_l6_acceptance.rs)执行 40+60px 滚动、DPI1/2、zoom1/1.5，检查文字光标、IME、工具命中和裁剪 |
| 作者滚动选择框与旧坐标 | [作者预览回归](../../frontend/ui/src/author_preview/slot_update_tests.rs)验证 20+40px 位移、零重排时换租约、裁剪外拒绝命中及 idle/hover 复用 |
| 包装控件确定尺寸穿透 | [FrameContainer](../../eui/src/widgets/frame_container.rs)、[SizeBox](../../eui/src/layout/size_box.rs)、[Canvas](../../eui/src/layout/canvas.rs)、[ScrollView](../../eui/src/widgets/scroll_view.rs)既有回归 |
| min 大于父可用区 | [定位容器](../../eui/src/layout/positioned.rs)、[SizeBox](../../eui/src/layout/size_box.rs)保留子项 min 与父分配/裁剪边界 |
| Button/Label/TextInput 实际外框 | 三类叶子 Slot 回归及 Desktop/Web 实际背景、文字、命中与输入检查 |
| 连续拖动及取消 | [作者视图](../../frontend/ui/src/author_view.rs)两次 Move 保持运行时身份；释放单次提交，失效、Escape、只读取消 |
| 多选、复制、重排、重设父级、单位和锚点 | [正式控制器](../../app/cell_editor/src/project_controller.rs)真实 Session 与 [作者视图](../../frontend/ui/src/author_view.rs)回归；Desktop 复制到第二格、下移及 Undo；Web 重设父级实际观察 |
| 多子旧 Canvas | `editor/ui/tests/layout_project_session.rs`（历史基线 `cce021c8`，当前已删除）与[分页会话回归](../../editor/ui/src/paged_author/project.rs)三个子项、正式构建/排列/绘制/逐项命中、保存重开及稳定包装身份 |
| 样式与来源身份 | `editor/ui/src/layout_migration.rs`（历史提交 `501b7a09`，当前已删除）、[来源 key](../../eui/src/declarative/builder/source_keys_tests.rs)、作者预览回归保持作者名称与来源身份边界 |
| 构建与提交一致校验 | [布局 Adapter](../../editor/ui/src/layout_adapter.rs)及纯布局验证拒绝旁路属性、无基准百分比、重复区域和非法批量 |
| 持久化失败与旧修订 | 作者真实 Session 回归覆盖无效请求、旧修订与只读原子拒绝；落盘故障恢复由 [Project 发布](../../project/src/publication.rs)与`project/src/domain_migration.rs`（历史提交 `501b7a09`，当前已删除）共享事务回归承担 |
| 性能与身份稳定 | 下节固定 100/1000 子项夹具，排列/文字/绘制/分配分项，150 帧持续更新保持全树身份 |

## 实际运行和人工确认

### Desktop

- 新建 UniformGrid，容器 500×200、单元 180×70、列数 2；按钮为单元宽度的 50%、高 40px。
  复制后副本占第二列且保留尺寸；层级下移改变次序，一次 Undo 恢复次序，显式单元坐标不被改写。
- Inspector 的无障碍字段激活进入真实 TextInput，实际修改名称并提交成功。
- 系统微信输入法实际收到逐键拼音，候选窗显示“你好”；Space 确认后文字进入编辑框，
  Enter 提交到作者文档。Preview 中组合输入可用 Escape 取消，文档修订不因预览输入变化。
- VoiceOver 的朗读“名称 / copy”和字段激活，由用户明确反馈“朗读和字段激活均正常”。
  工具只独立验证系统无障碍动作和输入框状态，不声称录得或听到了读屏音频；测试后 VoiceOver 已关闭。
  键盘定位参考 [Apple VoiceOver 导航命令](https://support.apple.com/guide/voiceover/navigation-commands-cpvokys04/10/mac/26)。

### Web

- Chrome 中实际完成 WebGPU 首帧与正式 UI 文档创建。
- Wrap 中两个 200×40 子项，在 320px 容器内分为两行；容器增宽至 500px 后排为一行。
- 通过父容器字段把子项移到 root，Inspector 显示父容器 root 与重置后的 Auto 尺寸，
  实际矩形移到新父容器起点。用户在验收页追加的控件一并保留，没有对其执行撤销。
- 将全部当前内容保存为 Revision 23。去掉创建参数重新加载应用，经正式项目选择入口打开
  `Cell Scene Demo 1788941496368` 的同一个 `New UI.eui`，确认仍为已保存的 Revision 23，
  Wrap 的 500×200 尺寸、重设父级结果及用户追加控件均保留。
- 重开后将预览从 800×600 切到 1024×768，容器尺寸保持且文档仍为已保存状态。

## Release CPU 基线

Apple M4、Rust 1.90.0；2000×600 逻辑视口；每组 30 次预热、120 次采样。
分配次数包含 alloc/alloc_zeroed/realloc 请求，不代表常驻内存。

| 阶段 | 100 子项 p50 / p95 µs | 1000 子项 p50 / p95 µs | 分配次数 p50：100 / 1000 |
| --- | ---: | ---: | ---: |
| 无文字排列 | 20.250 / 20.791 | 157.458 / 260.708 | 1 / 1 |
| 文字热缓存测量 | 155.083 / 257.750 | 2653.500 / 6790.916 | 1500 / 15000 |
| 文字新宽度测量 | 859.833 / 1411.625 | 8305.542 / 10248.709 | 4000 / 40000 |
| CPU 矩形 Mesh | 5.084 / 6.166 | 21.417 / 22.166 | 23 / 32 |
| 静置帧 | 0.125 / 0.167 | 0.125 / 0.125 | 2 / 2 |
| Hover 帧 | 319.791 / 518.208 | 2878.041 / 3195.167 | 2766 / 27089 |
| 连续底层 Slot 更新帧 | 1098.291 / 2478.542 | 8458.292 / 11551.583 | 7694 / 76131 |

最终作者预览原位更新的独立 Release 复测：100 子项 p50 0.530ms、p95 0.557ms；
1000 子项 p50 6.694ms、p95 6.787ms。每帧检查 101/1001 个 WidgetId、对象地址和顺序不变。
静置与 Hover 的布局次数均为 0；作者侧纯 Hover 不使几何租约失效。

首次作者采样与其它编译并发，尾部耗时更高；原日志与复测日志均保留，不把负载差异说成代码优化。
这些是 CPU 基线，不含平台事件投递或 GPU 时间，也不据此声明 FPS、性能提升比例或新增帧率门槛。

## 复验入口与边界

```bash
python3 scripts/check_environment.py
cargo test --locked -p cell_graphics -p eui -p eui_components -p eui_winit -p ui_editor -p cell_editor -p ui_showcase --all-targets --no-fail-fast
cargo test --locked -p ui_editor --all-targets
cargo test --locked -p cell_editor --all-targets
cargo check --locked --workspace --all-targets
cargo check --locked -p cell_editor -p ui_showcase --target wasm32-unknown-unknown
cargo build --locked -p cell_editor --bin cell_editor_desktop --features scene-demo
cargo bench --locked -p eui --bench layout_slots
cargo test --locked -p cell_editor --release --lib retained_author_drag_release -- --ignored --nocapture --test-threads=1
cargo fmt --all -- --check
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
git diff --check
```

本机日志：`target/layout-validation/2026-09-09/l6`，另有同目录的 `l6-*.log`。
无障碍实际确认对象是 macOS 作者层级和 Inspector；Windows/Web 平台桥仍保持既有 Unavailable
声明，Preview 内部完整的跨场景无障碍树没有在本轮新增。系统输入法候选窗的像素定位不由截图
工具单独测量，坐标正确性由嵌套滚动/DPI/缩放回归补充。这里的完成范围不扩张为全平台辅助技术
或完整原生文字排版认证。
