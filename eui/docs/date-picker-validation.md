# DatePicker 重构验收

基线：`e2bb9cbd`，分支 `codex/eui-date-picker`，2026-10-24。
生成物目录：`/Volumes/App/codex/Cell-datepicker-20261024`。

## 参考交互

官方国内镜像实际操作：基础输入打开日历 → 月份面板 → 11 月 → 15 日，字段显示
`2026-11-15`。显式确认示例选择 2026-10-24 后确认按钮可用，点击确认后画面返回字段且
显示 `2026-10-24`。截图 `ant-confirmed.png`。文档与源码比较见[组件契约](date-picker.md)。

## 编译与自动检查

- 环境检查与全部 LFS 校验通过，见生成物 `environment.json`。
- Native：锁定依赖、离线 `cargo build --locked --offline -p ui_showcase` 通过；最终语义构建日志
  `showcase-build-verified.log`。后续只有 Rustfmt 排版与验收文档更新。
- EUI：`cargo test --locked --offline -p eui --lib`：**864 通过、0 失败、7 忽略**，
  `eui-final-tests.log`。忽略项没有计入通过。
- 日期专题前序门：25 通过，`tests-final.log`；此后补充只声明单边尺寸的测试并进入上述完整门。
- Web：`cargo check --locked --offline -p eui -p ui_showcase --target wasm32-unknown-unknown`
  通过，`wasm-final.log`。未声称浏览器运行。
- Showcase：`cargo test --locked --offline -p ui_showcase --lib`：**56 通过、0 失败、1 忽略**，
  `showcase-tests.log`，运行用时 158.17 秒。
- 文档检查：883 篇 Markdown 通过；依赖边界、Rustfmt、diff 空白检查通过。

保留了中间失败：最初的日期格回归沿用孤立松开即选择的旧断言；修正为同格按下和松开，
并验证重复选择不重复 ValueChanged。新增 hover 用例第一次先在同一位置制造了已有 hover，
之后改为从未悬停状态检查失效。真实窗口还暴露 width-only 高度被清零，已修复 DatePicker
样式逐轴覆盖并新增回归。旧构建和失败日志不用于最终通过声明。

## Native 实际运行与画面

最终应用 `DatePicker Final.app`（bundle `dev.cell.datepicker.final20261024`），
Main SHA-256 为 `e738a55bfa3709df39636c439e6b4d683de7cdad06bb0fde0725d432c04d4d89`，
严格深层临时签名校验通过。通过 CUA 进行真实鼠标／键盘操作：

1. Data Entry 打开基础日历，进入月份面板，选 11 月后右方向键 + Enter，字段与读数同时变为
   `2026-11-25`；仅浏览月份时读数保持原日期。
2. 确认模式用右方向键 + Enter 得到候选 `2026-10-25`，绑定读数仍为 `2026-10-24`；
   Escape 恢复原日期。重新选择并再次 Enter 后绑定更新。
3. 自定义格式字段全选输入 `26/10/2026`，Enter 后字段与绑定读数一致；输入
   `31/02/2026` 时不覆盖读数，Escape 恢复 `26/10/2026`。
4. 限定范围例在 2026-10-28 继续向右仍保持上限；只读输入拒绝 `bad-date`，日历仍可选
   `2026-10-25`；清除基础字段后读数为空；禁用控件未改变。
5. 浅色确认面板用鼠标选 26 日，确定前绑定仍为 25 日；点击“确定”后读数变为
   `2026-10-26`。后续外点取消候选 27 日，字段恢复 26 日。
6. 明暗字段、日历、月份、年份面板与确认栏已实际查看。最后通过 Cmd-Q 退出，最终应用进程
   已消失。早期 lookup 超时／重复启动的临时进程已清理，不计成功运行。

截图：`native-dark-fields.png`、`native-dark-calendar.png`、`native-month-panel.png`、
`native-year-panel.png`、`native-confirm-draft.png`、`native-light-calendar.png`、
`native-light-confirmed.png`、`native-clear-disabled.png`。状态证据为同目录的
`native-*.ax.txt` 与 `receipt.json`。

## 边界

Native 验收为 macOS、1600×1000 逻辑视口、Retina、Compact，检查过暗／亮主题；
不是全尺寸／全平台矩阵。日期格当前绘在 Canvas 中，原生 AX 只列组合框和候选文本，
没有日期格的独立语义节点；年月格的实际操作以鼠标画面与键盘结果核对。
没有声称 Web 交互、屏幕阅读器完整日历导航、日期区间／多选／时间组合已经完成。
