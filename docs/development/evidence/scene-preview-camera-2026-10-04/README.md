# 场景预演黑屏：主相机校验与可见诊断

2026-10-04，基线`main@73c53a09`，开始时工作树干净。用户在当前Cell Editor创建参数化网格，
点击场景预演后看到空黑画面。本轮修复不写用户作品，也不自动添加或调整相机/灯光。

## 实际复现与根因

当前运行应用位于`target/dev-app-bundles/Cell Editor.app`，其构建元数据为73c53a09。
Native AX读取QA2 / Scenes / New Scene.scene：7个实体，Plane/Cube/Grid/Bezier与3盏灯，
没有Camera。点击标题栏场景预演后，进入ApplicationRun独占正文，画面全黑；运行已暂停。
终止后恢复原编辑布局，场景仍Clean。

旧`scene_run`入口有主相机检查，但标题栏实际调用`start_scene_behavior_preview`，这里漏了检查。
绘制阶段`runtime_camera`才返回“请先设置主相机”；`encode_application_scene`只写临时status并暂停，
下一poll以“项目运行已暂停”覆盖根因。Generated数据的投影、缓存、读取和渲染链没有发现丢失。

## 修复

- 正式场景预演入口提前检查；冻结资源准备结束、ApplicationRun::start/Ready之前再次检查。
- 初始来源检验作者实体及祖先的活动状态，即使metadata比渲染投影先更新也不能漏过禁用。
  运行绘制仍读取实际runtime projection的活动覆盖，保留SceneSetActive语义。
- 同时验证相机完整组件/实体身份和可表示的投影，旧格式原有observer策略保留。
- 图形来源、观察范围及绘制失败保留第一条诊断、输出一次、暂停；运行画面与无障碍value显示原因，
  普通暂停/等待/成功状态不得遮掉该原因。失败后保留旧图像并停止帧驱动重试，显式继续或新owner才重新尝试。
- 没有增加作者正文、历史或持久化旁路。补足旧成功测试的有效主相机，避免仅进入运行正文就声称绘制通过。

## 自动验证与像素

| 验证 | 结果 |
| --- | --- |
| 正式预演缺失/禁用相机、冻结后拒绝、有效相机启动/恢复 | [3项通过](preview-tests.log)，作者正文和历史不变 |
| 故障注入：原因显示、输出去重、暂停后不覆盖及停止空转 | [1项通过](diagnostic-tests.log) |
| 原有诊断及授权生命周期 | [1项通过](existing-diagnostic-tests.log) |
| Runtime视口输入/owner/取消边界 | [6项通过](surface-tests.log) |
| 主相机身份/作者祖先活动与runtime覆盖、相机数学 | [3项通过、1 GPU项默认忽略](camera-tests.log) |
| Scene前端完整lib | [60项通过、2 GPU项默认忽略](frontend-tests.log) |
| 真正运行视图+主相机+Generated几何 | [显式GPU 1项通过](gpu-tests.log)，Cube/UV Sphere/Grid，无Model资源，作者状态不变 |
| wasm共享检查 | [通过](wasm-check.log) |

GPU在Apple M4 / Metal执行，等待正式共享upload pump和成熟帧，回读RGBA后确认非黑前景和实际draw call，
GPU validation无错。以下256×256来自该运行视图，不是概念图；RGBA只做无损PNG编码。

![主相机下的真实参数化运行画面](parametric-runtime.png)

## Native与交付

调查过程中，后续只读重读QA2时已出现第8个相机实体，Inspector显示“当前主相机”。
本Agent没有添加该相机。以`dev.cell.preview-camera-qa`只读打开同一项目并预演：运行正常，
实际窗口可见方盒及曲线。验证后终止并退出该QA窗口，用户原编辑器保留。
上述Native截图为工具观察，未归档图片；PNG是单独的GPU回读。

[只读QA包构建](native-package.log)与[当前dev-app-bundles应用包更新](current-package.log)分别记录。
正在运行的原用户进程不会因原子更新而重启，新增提示与故障门控在下次启动生效。

[环境/LFS](environment.log)、[格式](fmt.log)、[文档](docs.log)、[依赖边界](dependencies.log)与diff检查通过。
未做新的浏览器手工交互或Windows/Linux实机验收；wasm检查不等价于浏览器运行。
