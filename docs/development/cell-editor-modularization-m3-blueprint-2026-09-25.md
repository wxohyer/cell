# Cell Editor 模块化 M3：Blueprint 前端下沉

2026-09-25。M0 的[当前 Blueprint 运行画面](cell-editor-modularization-m0-baseline-2026-09-25.md#运行界面与交互基线)
仍是唯一外观基准；本切片只转移所有权，不按旧视觉稿重画节点或工具条。

`frontend/blueprint` 现在持有 revision 绑定的作者意图、节点画布、Pin/连线绘制、
节点库、拖动与选择 Draft、平移 GPU 投影、执行状态和消息视图。测试随源文件迁入。
共用输入意图来自 `frontend/shared`；断线手势的原始修饰键容错仅用于前端单元
夹具，正式运行仍只接受宿主配置的语义意图。Canvas 经宿主提供的 `UiGpuFrame`
写入已有渲染管线，不另行 submit 或持有 ProjectSession。

Shell 仍持有唯一 ProjectSession、命令派发和回执适配；
`editor/blueprint` 仍拥有作者图、语义校验和运行编译。M5 将继续收薄 app 的
Blueprint ProjectController 分支，不复制作者正文或 Undo。Scene 前端尚待其切片。

验证：`blueprint_editor_frontend` 131 通过、1 ignored；`cell_editor` 393 通过、
26 ignored。连同已迁 UI 前端的 55/1，测试总数与原 579 通过、28 ignored 对齐。
M0/M3 同一 Apple M4 Metal、1600×1000 夹具的 Blueprint 与 UI PNG 均字节一致，
GPU validation 通过。`cargo check --locked --target wasm32-unknown-unknown -p cell_editor`
通过。[Blueprint 平移十组配对样本](evidence/cell-editor-modularization-m3-blueprint/blueprint-pan-paired.json)
使用相同 Apple M4 Metal、dev/test、每场景 12 帧预热与 60 帧采样；前六组旧→新，
后四组新→旧。fit/1:1/鼠标拖动的 CPU 帧 P95 配对变化中位数分别为
+0.2%、-0.2%、-1.7%，输入至 GPU 完成 P95 分别为 -0.7%、-0.8%、-0.4%。
前五组 1:1 GPU P95 的表观 +6.3% 在反向顺序后消失，说明这一离屏样本存在设备调度
顺序波动；不能据此宣称真实窗口 P99 或保存回显完成 M7 门禁。
原生触控板及 Web 真实输入、保存重开仍须 M7 验收。
