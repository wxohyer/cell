# 文件格式与相机重构实施记录

基线`501b7a09`，2026-10-04；用户已批准整体方案。P1相机计划与编辑快照接通，
P2完整格式断代在附属工作树`format-baseline`中实施，尚未合并或发布。

## P1 已验证内容

无主相机时使用显式内存快照，包括已有普通Camera但未设main的场景。
GUI捕获最后成功呈现且属于同Project/Scene的实际视角；普通Orbit保留pivot、场景边界和标准视图，
观察Camera时保持完整eye/basis/roll/FOV/正交高度/clip。快照不实现Serde序列化。
ApplicationRun在安装前和异步冻结后校验同一seed，运行初始化直接使用它并取消首次自动fit。
显式失效主相机不退回后备，脱离编辑器且没有显式seed的运行明确诊断。
Stop清理临时seed和plan，不更改作者正文、修订或历史。

- [App正式预演4项](p1-app-tests.log)通过，包括无Camera/普通Camera的真实项目冻结、安装/停止和作者历史不变。
- [App运行输入6项](p1-surface-tests.log)、[全工作区编译](p1-workspace-check.log)、[App wasm](p1-app-wasm.log)通过。
- [Scene frontend/scene_view全lib](camera-preview-all-tests.log)：frontend60、scene_view73通过，环境GPU项单列。
- [Orbit回归](camera-preview-orbit-tests.log)、[最终相机规则](camera-preview-tests-final.log)、
  [非Serde doctest](camera-preview-doctest.log)通过。
- [编辑快照真实GPU](camera-preview-gpu-edit-final.log)、[运行主相机与后备GPU](camera-preview-gpu-run.log)
  在Apple M4 Metal通过，包含实际成熟帧/采样及作者保持，非仅source fixture。
- [QA Native包构建](p1-native-package.log)通过。

Native电脑工具访问`Cell Editor`被拒绝（“Computer Use was not approved to use Cell Editor”），
已向用户请求开启访问；不改用其他控制通道绕过。人工窗口交互待补验，不能称Native GUI已通过。
后续整体新基线的Native/Web创建编辑、运行、保存重开仍属P6验收。
