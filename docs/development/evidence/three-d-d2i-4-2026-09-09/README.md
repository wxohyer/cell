# D2i-4 材质交互与 GPU 验收

基线 `9411012`，分支 `codex/three-d-foundation`。本批修复运行中发现的 Select 键盘导航、
失效鼠标手势结束后的键盘恢复、版本短标签与属性区裁切，并补真实输入和 GPU 回归。
未改持久格式、资源关系或 renderer 缓存策略。

## 源码与回归

- `eui/src/widgets/select.rs`：展开且聚焦时处理 Up/Down/Home/End；跳过禁用与过滤项，
  边界钳制与饱和运算不按重复次数循环；只在 Enter 提交。动态填入选项后，首次导航落在首/尾项。
- `app/cell_editor/src/scene_ui.rs`：旧按压及其释放帧仍拒绝，下一次独立键盘输入恢复；
  revision 标签使用原始 UUID 后八位，不再显示相同的 `revision` 前缀。短标签仅供显示，
  实际绑定仍保存完整 AssetId/Revision。
- 材质表单移除嵌套容器的默认留白，标签与字段分行，保留完整字段宽度；
  高度容器位于已有 ScrollView 内。
- 应用新增三个实际 UiInputCollector → update → process_frame 回归，不替换 Action 队列：
  鼠标选项、Down/Enter、按住时切换实体后释放及新键盘操作。
- GPU 新增两个正式 `project_static_scene` 测试体，构造 Model → Definition → Instance；
  像素覆盖三态、pin/floating 同时存在、新 Model revision 下的槽位重排。

## 自动化与编译

最终计数与每个测试目标见 [summary.json](summary.json)；各目标分开列出，不把复跑计为新用例。
本批命令均使用 locked 依赖：

```bash
cargo test --locked -p eui -p cell_editor -p render
cargo test --locked --no-fail-fast -p eui -p render
cargo test --locked -p eui --lib
cargo test --locked -p cell_editor --features scene-demo material_inspector
cargo test --locked -p render --test static_scene_gpu -- --nocapture
cargo test --locked -p render --target wasm32-unknown-unknown --test static_scene_gpu -- --nocapture
cargo build --locked -p cell_editor --features scene-demo --bin cell_editor_desktop
cargo check --locked -p eui -p render -p cell_editor --target wasm32-unknown-unknown --features cell_editor/scene-demo
```

Chrome 测试使用与锁文件匹配的 runner，`WASM_BINDGEN_TEST_WEBDRIVER_JSON` 指向
[配置](webdriver.json)，显式指定 Chrome binary 和 `--enable-unsafe-webgpu`，超时 120 秒。
该 GPU 测试执行发生在实际页面策略阻断之前。
Trunk 以 `env -u NO_COLOR trunk serve --locked --features scene-demo --address 127.0.0.1 --port 8114
--no-autoreload --dist /private/tmp/cell-d2i-4-web-dist` 构建并监听，验收尝试后停止本批服务。
最后一个空列表键盘边缘修复发生在扩大包测试和首轮 Trunk 构建之后；最终源代码经全部 EUI
单元测试（367 passed、1 ignored）、wasm check 和 Native build 复验。材质相关的六项应用
回归已在最终表单布局上复验通过。

保留最初 RED：真实鼠标通过，键盘回车只产生
Closed，值仍为 Inherit；修复后真实键盘回归通过。

扩大 EUI 测试发现既有失败 `secondary_release_does_not_complete_a_primary_press`：
测试要求右键点击后仍完成左键激活，而 UiScene 在右键 Down 时已取消左键 capture，
Breadcrumb 收到 Cancel 后清除按压状态。该路径不含 Select，相关源码与基线逐字节相同，
见 [基线比对](breadcrumb-baseline.json)。未独立运行基线构建，未在本批修改这个不相关契约。

## GPU 计量

[逐阶段原始数值](gpu-metrics.json)在 Metal 与 Chrome WebGPU 各包含 13 个阶段。
两个实例共享 192 字节几何；修改单个实例材质时几何上传与块读取均为 0，另一半帧变化像素为 0。
相机每帧仍上传 64 字节，实例矩阵合计 128 字节。新 Model revision 的槽重排上传 192 字节
几何并读取一个块，前后两半帧均为 0 个变化像素。此计量使用不透明 Unlit fixture，
不代表完整 PBR 着色或 GPU 耗时基准。

## Desktop 实际操作

使用独立 `/private/tmp/CellSceneDemoD2i4b.cell`，保留此前已打开且有未保存修改的 D2i3 工程。
在本批更新后的实际 macOS 应用中已观察：

1. 显式启用覆盖后两实例外观保持，状态已保存。
2. Cube Left 槽 1：Down×2 / Enter 选择 Amber；左侧变为橙色，右侧仍为蓝/橙双色。
3. 固定 Amber 显示 `3055c749`；鼠标选择“无材质”后左侧相应表面变白，右侧不变。
4. Command-Z 恢复 Amber 及固定状态，Command-Shift-Z 恢复“无材质”。
5. 恢复继承显示 Azure；切到槽 2 后选择 Azure，并固定 `2013b83d`。槽选择没有被修改动作重置。
6. 点击保存后状态为“已保存”。已保存正文只在左侧实例保留一个槽的完整精确版本覆盖，
   右侧无覆盖，见 [保存正文](desktop-saved-scene.json)。
7. 退出本批独立窗口，重新以 CELL_PROJECT_PATH 打开工程，并通过 Project Browser 选中
   Main.scene / Enter 打开；左侧保持全蓝、右侧保持双色，场景已保存。

以上状态与画面由实际窗口的辅助功能树和截图观察；未把程序测试替代为 GUI 结论。
截图已在任务中检查，本目录未保存截图文件。
后续已在 `9e83d0e` 最终二进制完成此前锁屏中断的三项验收，见
[最终桌面记录](desktop-final-observations.json)：

- 材质标签、字段、版本和继承/效果说明完整显示，没有此前的换行裁切。
- 重开 Cube Left 的槽 2，仍为 Azure，固定版本 `2013b83d`，继承来源为 Amber，场景已保存。
- 独立只读窗口打开同一工程，显示“只读 · 材质不可修改”；材质、坐标和工具栏写入控件
  禁用，外观与保存状态相同。点击禁用材质字段及 Command-S 后无变化；Scene 仍为 2929 字节，
  SHA-256 前后同为 `1e4af380193adc517e23d5e62f2fec7afe44acea632f39445c114cc60295b091`。

可写与只读 bundle 的可执行文件摘要均与本批最终构建一致。此次只续做实际验收与文档，
没有修改生产代码或重新计算此前测试数量。

## Web 实际页面

Trunk 使用 locked 依赖构建 scene-demo，独立输出目录与 127.0.0.1:8114；进程实际监听该地址。
Chrome 152.0.7977.76 / ChromeDriver 152.0.7977.42 / wasm-bindgen 0.2.128 的 GPU 测试另行运行。
浏览器测试显式绑定 Chrome binary。

实际 Web 编辑器页面访问被管理策略校验阻断，见 [原始错误](web-page-block.txt)。
桌面解锁后的续验使用最终 `9e83d0e` 重新完成 [Trunk 构建](web-build-final.txt)，
并确认服务监听；本轮对同一地址的页面请求仍返回相同策略校验错误，限制尚未解除。
未绕过策略或改用间接页面访问。Chrome GPU 测试通过不等同于 Web 编辑器交互通过。
因此 D2i-4 完整退出门禁仍未通过。
