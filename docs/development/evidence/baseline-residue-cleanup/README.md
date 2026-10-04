# 当前基线残留清理验收

审计基线 `main@99b31798`；用户明确要求“清除发现的所有残留”。实现提交 `2b9e09dd`。
本记录覆盖此次实际确认的旧兼容分支、废弃入口、测试与说明；不宣称全库再无任何待收敛 API。

## 清理映射

| 审计发现 | 当前处理 |
| --- | --- |
| 能力查询 reset_minimum_schema 3 / ResourceInstance minimum_schema 5 | 删除门槛字段；正式 Adapter 快照回归覆盖全部当前 Palette 控件与 ResourceInstance，查询不改正文 |
| readonly 别名转换与读取 | 删除 Inspector 转换、回退、EUI 注册与解析；项目设置与 showcase 改为 read-only；保留当前字段编辑、重置及作者不变验证 |
| Button type=default 旧值 | 删除接受分支；只保留 primary/secondary/text，其他控件合法 default 不受影响 |
| 旧 ViewGrid / ProjectBrowser JSON 测试 | 明确当前合法可选偏好；测试覆盖全部默认值与往返，删除 legacy 兼容意图和命名 |
| 独立 SceneExecutionSession、控制/状态/选项、准备票据、RuntimeSceneRenderSource | 删除；GPU/动画/特效回归迁到当前 RuntimeSceneState、只读来源与 encode_source；准备取消与迟到结果走正式 App 回归 |
| encode(session) 与自动 Session 相机计划 | 删除；当前 Host 显式安装同一 RunCameraPlan |
| UiAuthorTool / UiAuthorToolbar 工厂与专用 Widget | 删除；保存/权限回归走当前 TitleBar，保留当前模式、缩放与画幅操作 |
| TitleBarMenu / CommandCenter XML 兼容包装 | 删除；正式应用仍调用的标题栏 Rust setter 保留 |
| LogView viewport hook、Workbench status accessory、ViewGrid bool restore | 删除；保留内部 clip 范围算法、当前 BottomBar 和 try_restore 原子恢复 |
| 旧升级提示与资源包 version-1/2 错误措辞 | 修改正式错误输出和 UI 提示，保留身份、来源、历史 pin 和原子性检查 |
| 历史 compatibility_probe | 删除旧示例；历史记录保留并说明从原历史提交取回，不再作为当前使用方法 |
| CELLPAK1、Schema-3、Epoch12、旧迁移注释和测试说明 | 同步当前 magic / 格式 / 测试意图；更新当前 README 和架构入口 |

`LegacyIntrinsic` 布局、当前图标来源、上游 winit API、资产 Revision、恢复与权限是当前能力，
没有按关键词删除。EUI `InspectorProperty type="readonly"` 是当前展示类型，不是 TextInput 旧属性别名。
通用 XML 原本允许未知属性；移除 readonly 后它不再提供只读语义，也不再被能力描述符公布，
没有另建识别旧名称的兼容分支或扩大为全局 XML 未知属性政策修改。

## 自动、编译与 GPU

[新能力回归修改前](domain-before.log)明确因旧门槛失败；修改后正式快照回归通过。
[汇总](test-results.json)记录 2040 项通过、0 失败，不重复累加组件单测复验。

- [EUI 与组合控件](eui-tests.log)：1001 通过，含集成与 doctest；最终组件单测 [277 项复核](components-final-lib.log)。
- [UI frontend](ui-frontend.log)：159 通过；当前只读编辑、重置、TitleBar 保存权限与不改作者状态的回归保留。
- [UI domain](domain-ui.log)：104 通过；[Project 包/精确历史/图像导入](domain-project.log)：7 通过。
- [Scene frontend](scene-tests.log)：65 通过；[显式 Metal](scene-gpu-accepted.log)：2 通过（Apple M4）。
- [App 全目标](app-tests.log)：701 主测试及1个独立子进程通过；准备取消、迟到资源、错误来源回归继续通过。
- [workspace all-targets 编译](workspace-check.log)、[App wasm](app-wasm.log)、[UI domain wasm](domain-wasm.log)、
  [EUI/组件 wasm](eui-wasm.log)、[当前 showcase/workbench 调用方](eui-callers.log)通过。
- [环境/LFS](environment.json)、[58族/68 header 格式登记](formats.log)、[依赖边界](dependencies.log)、
  [Rust fmt](fmt.log)、[文档](docs.log)通过。已检查 diff 空白问题。

[首次显式 GPU 日志](scene-gpu-first.log)保留失败事实：旧测试4 KiB整帧假设不覆盖当前
camera uniform 6336字节及shadow uniform/camera 6416字节。迁接测试保留低预算拒绝，
随后按实际成本给额度；资源未就绪和帧配额等待分别验证。
最终同时检查暂停时间、相机变化、resize、渐进资源、拒绝后上一输出保持、升额重试、
未提交 pin 的生命周期和20次释放循环。没有用删除断言或忽略失败使门禁通过。
旧 facade 的异步准备专属测试移出 frontend；App 日志包含正式取消、迟到及来源校验，
渲染 streamed commit 的专项预算合同仍在 render 原测试中，不冒称此 fixture 覆盖另一分支。

既有默认 feature 下的6条 Project Recovery dead_code 警告仍在；这些符号由
memory-first-authoring 当前路径使用，没有把现行恢复功能误删为旧兼容代码。

## Native 生成物与窗口

[正式打包日志](native-package.log)及[原始身份](native-build.json)记录生成物。
包来自99b31798上的本次修改工作副本；不把原始打包 HEAD 伪写成最后提交。
路径：`target/qa/residue-cleanup/native/Cell Editor.app`；Bundle ID 为 `dev.cell.cell-editor.residue-cleanup`。

通过原生菜单创建隔离项目 `target/qa/residue-cleanup/ResidueQA.cell`，创建并打开 UI，
组件库创建 TextInput，布局／逻辑切换和当前 TitleBar 实际运行。
[项目设置](project-settings-read-only.png)的项目标识经点击、全选、输入与回车后保持原值，
保存按钮仍禁用；证明当前 read-only 调用方有效。
[UI TitleBar 与 Logic 页](ui-titlebar-logic.png)显示当前正式作者结构，无旧局部工具栏。
空 Logic 画布未呈现提示文字，不把截图当成提示文本逐字验收；旧升级文案的删除已在源码复核。

之后电脑工具报告窗口正在由用户操作，停止自动点击并保留窗口及当前作品；
没有通过其他通道接管，也未把未知保存结果认定为成功。
此次没有重新完成 Native Scene 预览及保存重开专项；相关正式 App 自动生命周期与实际 Metal 绘制
已独立验证。本次 App wasm 是编译检查，没有冒称新一轮 Web GUI 验收。
