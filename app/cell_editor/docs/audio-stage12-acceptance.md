# 音频第一、第二阶段：Demo 与验收

本轮接入声源作者编辑与播放；内燃机、动画 marker 和相位同步留在第三阶段。
正式能力入口见[声音作者入口](../../../editor/scene/README.md#声音作者入口)，
播放预算与设备边界见 [Audio README](../../../audio/README.md)。

## 生成简单工程

在仓库根运行（输出目录应是新的目录）：

```bash
cargo run --locked -p cell_editor --features audio-demo --bin cell_audio_demo -- /tmp/cell-audio-demo
```

生成器通过正式 Project Command 创建 `projects/Audio_Source_Demo.cell`，
保存后释放原会话并从新会话核对 Scene、行为图、主入口及两段音频字节。
它拒绝覆盖同名项目。两段 WAV 由本地正弦合成，无需外部素材。

打开工程的 `Main.scene`：

- `Bell` 球形标记含 3D 单次铃声；选择它可编辑 clip、固定版本、音量、空间参数和并发规则。
- `LoopMusic` 方块标记含 2D 循环音乐，运行时自动播放。
- 主 Camera 同时含主 Listener。场景就绪图播放 Bell，完成后输出 serial/reason。
- Inspector 的“试听”使用独立 Owner；场景预演启动时结束试听。试听不修改作品历史。

Web 打开工程后应先在页面内进行真实点击或键盘操作，以解锁浏览器音频设备。
锁定时不补播单次音效；循环自动播放保留首次启动意图。

## 2026-10-06 验收证据

基线为 `3325ee84`，工具链为仓库锁定的 Rust 1.99.0；新音频实现使用 Kira 0.12.5。

| 层级 | 已取得的证据 | 限制 |
| --- | --- | --- |
| 作者 Command | Demo 通过正式命令生成、保存，并从新会话核对资产和行为图 | 仅记录 Command 与重开证据，测试见下表 |
| Native 作者 GUI | Bell 音量 0.55 → 0.4，Undo/Redo、固定 clip revision、保存均成功；磁盘正文与 UI 一致 | Draft 取消及冲突交互尚未单独验收 |
| Native 播放 GUI | 试听、场景预演、暂停、恢复、停止均操作成功；结束事件显示 serial 与 `finished` | 未采集或确认实际听感 |
| 真实设备 | 设备为 Running；循环音乐游标推进；暂停两次观察均为 2.4983125 秒，恢复后继续推进 | 游标证明设备回调推进，不代表无音频卡顿 |
| 重开 | 最终 Native 新进程通过正式查询核对音量 0.4、固定 clip revision、主 Listener 与 clean 作者状态 | 当前项目 revision 33、文档 revision 25 |
| 历史 | 试听与 Run Stop 后 Demo 的作者 HEAD 保持 33 | 运行观察为只读派生状态 |
| 视觉 | 两个 Mesh、声音图标与选中 3D Source 内外半径圈可见；全部音频 Inspector 字段可选 | 未完成所有尺寸与平台视觉覆盖 |
| 构建 | Native workspace/all-targets（含 audio-demo）、Native 应用与 wasm 应用检查通过 | 构建不替代交互验收或测试 |
| 测试 | 领域、前端、音频后端与运行内核测试通过；应用全量 721 项通过、2 项菜单失败已修正，菜单相关 21 项重跑通过 | 应用全量修正后未重复运行；相关包合计 29 项忽略 |
| 文档与边界 | docs、依赖检查、格式基线检查、fmt、diff 检查通过 | 不构成运行边界的单独证明 |
| Web GUI | 本地 Web 应用成功启动，显示工作台 | Chrome 文件上传权限阻断 Demo 导入，未完成 Web 播放验收 |

实际运行中发现并修复 Audio Inspector Label 类型错误引发的选择崩溃，
增加真实 Inspector 同步回归；另增加 `audio.ended` 的 Source 目标与闭合参数 schema 回归，
以及无 Listener 时仅静音 3D、距离衰减与左右声道的纯计算回归。
应用测试发现 Web/Windows 文件菜单遗漏“导入声音”，已接入与原生菜单相同的 Command；
菜单测试通过。新增能力引起的目录与预设计数已更新，同时保留旧租约拒绝检查。
CPAL 的 Xrun/DeviceChanged/RealtimeDenied 作为有界设备警告进入输出面板；
真正设备失效仍终止 Run。Xrun 表示可能存在听音卡顿，不以警告降级宣称流畅听音。

本轮未实现流式长音乐、混响、遮挡、HRTF、Doppler 或程序化音频图。

## 测试范围

本轮运行 `cargo test --locked --lib` 的结果按包记录；不把编译或忽略项计作测试通过。

| 包 | 结果 |
| --- | --- |
| blueprint | 62 通过 |
| blueprint_editor | 28 通过 |
| cell_3d | 82 通过，2 忽略 |
| scene_editor | 42 通过 |
| scene_editor_frontend | 66 通过，2 忽略 |
| cell_audio | 2 通过；无需创建真实设备的空间计算回归 |
| blueprint_definition | 14 通过 |
| cell_runtime | 66 通过 |
| cell_editor | 首次全量 721 通过、2 失败、25 忽略；修正导入菜单及原生条目断言后，相关 21 项通过 |

最初 Scene/前端的三处目录计数失败，在更新预期与增加目标约束后已整包重跑通过。
应用全量仅重跑受菜单修正影响的 `ui::tests::`；未再次跑全部 748 项。
