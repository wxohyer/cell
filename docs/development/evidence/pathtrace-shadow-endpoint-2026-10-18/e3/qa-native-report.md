# 独立 Native 宽角光源验收

- 执行：GPT-6.1 Sol，轻度；全部 UI 使用 cua_repl。
- 应用：`/Volumes/App/codex/Cell-pathtrace-shadow-endpoint-2026-10-18/native/Cell Wide Emitter QA.app`，bundle ID `dev.cell.pathtrace.shadow.endpoint`；主代理提供生产构建标记 `536a59eb`。
- 新项目：`/Volumes/App/codex/Cell-pathtrace-shadow-endpoint-2026-10-18/WideEmitterAudit.cell`。通过 GUI 新建，没有复制旧项目。
- 输入：通过“文件 → 导入 GLB”选择本任务 `qa/WideEmitter.glb`，UI 确认导入完成。

## 实际作者与运行流程

通过“文件 → 创建渲染配方”创建 `New Render Recipe.cellrenderrecipe` 并打开。模型来源选择 Imported Model，环境为无；在 Draft 中设置 64×64，保留 64 SPP、曝光 0，点击“应用配方”，再 Cmd+S。AX 显示配方来源为当前参数，作品由 Dirty 转为 Clean。

从光栅预览点击光追，实际观察渐进采样，最终 AX 和截图均为 64/64 SPP、采样完成、降噪 Off，黑背景中的蓝灰色受光面可见。

随后 Cmd+Q 正常退出该验收应用，重新启动，使用 Open Recent 打开同一项目，再打开同一配方。AX 显示 Imported Model、无环境、64×64、64 采样、曝光 0，作品 Clean。再次点击光追并完成 64/64 SPP，蓝灰受光面仍可见。

## 证据与限制

- 首次完成：[截图](qa-native-wide.png)、[AX](qa-native-wide-ax.txt)。
- 退出重开后：[截图](qa-native-wide-reopen.png)、[AX](qa-native-wide-reopen-ax.txt)。
- 首次 getApp 路径调用超时约 478 秒，按 bundle ID 重试后成功。重启时也有一次短超时，重试成功；未发现作者流程或渲染失败。
- 本项验证 Native 正式作者、保存重开、渲染完成与视觉可见性，不作为独立辐射度积分、Web 或所有输运材质门的替代。
- 未修改作者文件、生产源码；未退出其它应用。
