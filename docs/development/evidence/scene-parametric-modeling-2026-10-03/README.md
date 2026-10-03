# 场景参数化 Mesh 与 Curve 实施证据

实施日期：2026-10-03 至 2026-10-04。设计基线 `82169efb`，已确认方案提交 `778e68cb`。
正式能力为8类独立Mesh组件、Bezier/NURBS两个曲线家族的4个预设，Scene/Prefab v9、Head16。
参数及控制点是作品正文；生成几何属于可重建缓存，没有隐藏Model或虚构Catalog资产。

## 已完成的功能

- Scene视口及Hierarchy共用网格/曲线类型表和13个正式图标；一次创建Entity、Transform和具体组件。
- Inspector尺寸、细分、UV、法线、端盖、表面、Line/Tube、控制点/手柄/权重/次数等字段；整数拖动吸附步长，文本小数不被静默舍入。
- 参数/尺寸Gizmo的Draft更新零作者写入，确认一次Command；冲突、非法最终值、Esc和迟到拒绝退休预览，迟到Applied仍消费。
- Circle模板显式转Free、稳定点身份和闭合别名、复制/资源包重映射、Undo/Redo及保存重开。
- 正式Generated几何来源、CPU/GPU共享与退役；Mesh/Tube PBR及内置灰色表面，Line世界深度/固定像素宽度/拾取/运行输出。
- Native大候选和读取投影后台准备、代次取消；GPU拒绝缓存包含完整候选，显示和拾取冻结同一相机/视口。
- 新Scene编辑视图默认工作室PBR，作者灯光仍在显示设置中显式选择；视图设置不改作者灯。
- Web cdylib栈扩大到8MiB，修复启动阶段的实际越界；非致命ResizeObserver延迟通知不再误隐藏已经运行的编辑器。

## 编译与自动测试

- [math与cell_3d全目标](domain.log)：math93项、cell_3d205项通过；3项手动benchmark默认忽略。
- [前端/领域/资源lib](frontend-core.log)：editor_resources20、editor_ui_shared28、scene_editor38、scene_editor_frontend60、scene_view70通过；3项GPU专用忽略。后续补充的真实布局、Readonly控制点和拒绝回执测试分别通过。
- Scene/Prefab无窗口参数化7项、原编辑18项、灯光/Camera7项、Head16恢复屏障1项通过；实现记录来源为各包相关集成测试。
- [App参数化事务回归](app-parametric.log)：5项通过，覆盖12预设菜单、保存重开、100次Draft、非法最后值、转换/模式、尺寸Gizmo和迟到回执；GPU截图另行执行。
- [Scene应用回归原始记录](app-scene-regressions.log)：70通过、2个新建格式断言失败；改为新版本常量后[材质回归8项](app-material-regressions.log)全部通过。
- [应用全lib](app-full.log)：679通过、3失败、26忽略。新增PBR默认视图使旧UNLIT断言失效，改为新默认后[显示需求回归](display-demand-regression.log)通过。剩余2项是基线已存在的文件菜单不一致：15项与旧14项断言、标题XML缺少`file.new-prefab`，本轮不把全App报告为全绿。
- [全App初次日志](app-full-initial.log)保留SIGKILL原始结果；随后以2个测试线程完成整套，避免并发验证的资源压力。注入controller panic属于测试用例且该用例通过。
- [wasm检查](wasm-check.log)、[桌面构建](desktop-build.log)、[原生QA包](native-package.log)及[workspace/all-targets检查](workspace-check.log)分别记录；仅终态通过日志代表通过。
- 最终[wasm共享检查](wasm-final.log)、[创建后自动切换Inspector及重开回归](create-inspector-final.log)、[LFS/环境](environment-final.log)、[格式](fmt-final.log)、[文档](docs-final.log)、[图标](icons-final.log)、[依赖边界](dependencies-final.log)和`diff --check`通过；没有升级Cargo.lock或工具链。

## GPU 与视觉

[Metal静态像素42项](gpu.log)通过；新的[灰色Generated材质/Line深度与缓存](generated-neutral-gpu.log)
及[真正ScenePreview成熟帧、镜头和拾取冻结](scene-preview-gpu.log)单项通过。
GUI视觉捕获需要模拟正式host的一次共享upload pump与tracked submit，并等待成熟帧。
第一帧只有背景/Gizmo不能作为Mesh显示验收；本轮已修正捕获器，防止把上传等待误报成漏绘。

以下7张来自真实Cell Workbench、隔离ProjectSession与Apple M4 Metal，1600×1000；不是生成式设计稿。
[视觉日志](visual.log)各图GPU validation通过。PNG直接来自RGBA读回；原始RGBA/PPM不作为Git交付。

- [Cube Inspector](cell-parametric-cube-inspector.png)
- [Grid Inspector](cell-parametric-grid-inspector.png)
- [Torus Inspector](cell-parametric-torus-inspector.png)
- [Bezier控制点模式](cell-parametric-bezier-inspector.png)
- [NURBS参数圆](cell-parametric-nurbs-circle-inspector.png)
- [Mesh级联菜单](cell-parametric-mesh-menu.png)
- [Curve级联菜单](cell-parametric-curve-menu.png)

## 原生与Web实际操作

原生CUA观察：右键两级菜单、Cube创建于光标落点；键盘编辑长度2→4m，视口更新；
原生“撤销”恢复2m、“恢复”回4m；创建Bezier Circle、半径1→2m并转Free，4个锚点与镜像手柄正确回显，采样16保留。
继续控制点操作时Mac锁屏；人工窗口的后续拖动及保存重开当时未完成，不能以自动回归冒充该层。
2026-10-04再次连接原生窗口超时，未绕过锁屏，也未将未完成操作记为通过。最终QA包位于`target/qa/scene-parametric/Cell Editor.app`，bundle id为`dev.cell.parametric-qa`。

Web实际启动已有首帧，WebMCP状态`ready=true, stage=ready, error=null`；
[8MiB最终Wasm栈与SHA256](web-stack.json)与[原1MiB首次trap调查](../scene-parametric-modeling-web-audit-2026-10-03/README.md)
区分原因和修复证据。浏览器本地HTTP `127.0.0.1:18104` 进行GUI验收；通过普通Canvas鼠标/键盘输入，
创建`ParametricWebQA`项目和Scene，右键Mesh菜单创建Grid，长度10→12m，保存后重载页面并重开，字段仍12m。
工作室/场景照明切换可见。Canvas截图来自工具观察，暂未归档为文件，不能称已保存Web截图。
测试视口临时固定1280×1000；收尾已恢复默认、关闭临时页面并停止HTTP测试进程。

## 性能与明确限制

[旧debug](generation-before-optimization.log)、[当前dev](generation-dev.log)、[release](generation-release.log)
保留原始CPU统计。Mac16,13、arm64、10CPU、16GiB；dev仅math/cell_3d为opt-level3。
默认生成p95≤0.157ms；Grid512×512平均67.15ms、p95 88.07ms，驻留18,923,872B。
这是纯几何CPU数据，未证明整个工作区60fps或所有硬件同等表现。

Native大型候选后台取消并保留最后释放值；Web本轮单批准备上限为65536顶点、131072三角形、
4096线段、6MiB、NURBS≤16独立点。超限明确诊断并保留旧图，尚未建立Web Worker完整大候选管线。
作品校验按全部参数组件（包括inactive）计256/128MiB，比设计的最终可见预算更保守。
Prefab Definition的generated surface单槽支持；实例专属材质覆盖未增加新格式字段，展开保持既有只读规则。
Tube不承诺消除自交；本期无Mesh顶点编辑、点增删、NURBS曲面、布尔/修改器或Bake to Model。

用户追加的右键子菜单间隙缺陷在参数化提交`08a449fe`之后独立修复；[旧失败、新回归与同输入Web实测](../context-menu-hover-gap-2026-10-04/README.md)记录共享控件结果。最终Web还验证新建Cube自动显示Inspector与默认工作室灰色PBR。
