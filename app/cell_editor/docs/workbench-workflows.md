# Cell Editor 工作台操作与专题导航

[应用入口](../README.md)说明启动、工程格式和系统设置。这里按工作流串起应用独有的菜单、页签和运行目标；领域操作及约束以对应模块和正式能力查询为准。

## 项目、资源与文档

- 「文件 → 项目设置」在工作区打开一个设置页签。基本信息与入口先编辑 Draft，「保存设置」才提交；项目外部变更不会静默覆盖表单。参见[项目设置协议](../../../project/docs/project-settings.md)。
- 资源浏览器的「创建」使用右键所在目录（资源项使用父目录、空白处使用当前目录）。资源创建、移动、删除及目录编辑始终使用 Project Command。工具栏或主活动入口可收起底部 Project 面板；最大化使用同一个工作台内的面板，不是操作系统全屏。
- 可写 V3 工程中，可从项目浏览器拖放或用「剪切 → 粘贴」把资源、目录移到项目根或另一目录。移动保留资源 ID、版本与引用，目录下显式创建的空目录一同移动。同名冲突和自包含移动整批拒绝。焦点在项目浏览器时，撤销和重做走项目目录历史；移动、剪切粘贴、改名和新建目录均以一次操作为一步。即使历史为空也不会转去撤销当前文档。输入框优先处理文字编辑；蓝图等文档保留独立的内容历史。
- 项目历史只保留在当前会话。新建资源、粘贴复制、批量导入均按整批撤销，已有共享依赖不随副本删除。若资源随后有编辑、已成为入口或被其他资源引用，先解决冲突，不会强行覆盖。保存、导出不占撤销步。
- 「文件 → 项目回收站」按删除批次提供「恢复到原位置」和「恢复到当前目录」。重名、缺少依赖或版本改变时整批拒绝。恢复后用「保存项目」发布到 Saved。要永久删除，先选「永久删除…」，再回到同一条目确认；这会清空项目的资源撤销记录，不影响文档编辑历史。旧版不能读取带非空回收站的新工程，请先备份并使用同版本编辑器。
- 同一文档可以按工作台布局排列、跨组移动、分屏或关闭；编辑文档和 Tool View 属于不同拖放域。层级树和 Inspector 随活动文档切换。「视图」可找回蓝图/UI/场景层级。项目、已接受正文和历史不以 Widget 为权威。
- 项目浏览器右键统一提供「导入资源…」与「导出资源…」。导入到右键目录（右键资源时为其父目录），由后缀选择资源包、特效、模型、图片、声音等导入器。导出将选中项及递归依赖打成 `.cellpack`，不修改项目。资源包导入分配新身份并重建引用；V3 暂不接收需要同时保留多个历史版本的包，导出用于跨项目往返的包前先保存。详见[资源包协议](../../../project/docs/resource-package.md)；跨平台定位见[文件管理器定位](project-browser-file-manager.md)。
- `Cmd/Ctrl+O` 打开项目，`Cmd/Ctrl+S` 保存，`Cmd/Ctrl+Z` 撤销。Mac 使用系统菜单，其它平台在标题栏显示菜单；同一命令在无有效上下文时禁用。开始页按桌面平台显示 Cmd 或 Ctrl。独立蓝图和资源内的蓝图页均可通过「文件 → 保存项目」保存整个工程，蓝图工具栏的保存按钮仅保存当前文档。如果需要同时发布新资源、其他文档或项目设置，工具栏会保留修改并提示使用「保存项目」。主工具栏布局见[TitleBar](../../../docs/architecture/editor-titlebar-toolbar.md)。

## 蓝图

- `Switch on String` 默认忽略大小写，可在属性中开启区分。支持动态分支的节点可在画布添加执行输出，或右键移除动态输出。
- `Timeline` 双击打开关键帧面板。由执行输入启动播放，支持 Float、Vector、Color 和 Event 轨道。定位更新取样但不派发跨过的事件。见 [Timeline 用法和验收](../../../docs/architecture/blueprint-timeline.md)。

已有 UI、Scene 和 Prefab 缺少蓝图附件时，在可写工程里第一次点击「逻辑」会为该资源创建可编辑的空图。已有内联图继续打开原图，共享附件继续引用原蓝图库。

节点库可搜索、拖放或激活添加；蓝图层级项拖到本画布定位已有节点，而不是复制节点。用兼容 Pin 拖连；按断线修饰键点击 Pin 或对应可见连线。节点移动和连接只在确认时提交一次，视觉融合动画不产生后续命令。文字字段按 Enter 或字段规则确认，Esc 可取消未提交输入。见[前端交互](../../../frontend/blueprint/README.md)、[连线反馈](blueprint-wire-feedback.md)、[颜色合成](blueprint-color-composition.md)和[属性提交响应](blueprint-property-latency.md)。

打开独立蓝图时，右栏默认选中「变量」页。上方的「变量」和下方的「函数」是两张可以分别折叠的树表。上方可搜索、新建、编辑和删除变量。下方可新建和删除函数、修改纯度、增删输入输出参数及选择类型。确认后提交一次项目命令，取消会丢弃本次草稿。新建独立蓝图预置 Vector2、Quaternion 和 Matrix4x4 三个命名结构，变量及函数参数均可选择。已有作品保留自己的类型表。通过「视图 → 当前蓝图变量」或「视图 → 当前蓝图函数」可单独打开相应的声明编辑页。资源引用、共享库和实现可沿画布上的「打开所选引用 / 实现」导航；面包屑返回，固定历史版本只读。参见[变量作者契约](../../../docs/architecture/blueprint-variable-authoring.md)、[组合与导航](../../../docs/architecture/blueprint-instance-navigation.md)及[内嵌蓝图复用契约](../../../docs/architecture/embedded-blueprint-reuse-contract-2026-09-29.md)。

在独立蓝图中，从变量树拖动实例变量到当前蓝图画布，在松手处选择 Get（读取）或 Set（设置）。按住 Ctrl 或 ⌘ 拖放可直接创建 Get，按住 Alt 或 Option 拖放可直接创建 Set。按 Esc 或在画布外松手可取消。创建的节点直接绑定所拖变量。撤销一次即可移除本次创建的节点。

内置库、外部 `.cellfn` 的实际节点从已注册目录发现，作者资产保存精确引用而不执行描述文本。开始使用及许可见[快速上手](blueprint-function-library-quickstart.md)、[项目函数库](function-libraries.md)和[Native helper](native-function-helper.md)。

- 内置对象函数：[Scene Animator](scene-animator-library.md)、[UI 公开 Number](ui-public-property-library.md)。
- 外部 Host Task：[进度](external-host-progress.md)、[公开 Number](external-public-number.md)、[Animator](external-animator.md)。
- 受控同步函数：[Number](sync-number-functions.md)、[业务错误](sync-number-business-errors.md)、[调试预算](sync-debug-budget.md)、[实例复用](sync-instance-reuse.md)和[成本测量](sync-instance-cost.md)。

## UI 布局与行为

UI 标签的 Layout／Logic 用于选择作者表面，Layout 内的 Design／Preview 则切换作者控件和真实控件输入。布局预览不运行蓝图。布局 Inspector 可打开已有事件处理器；缺少处理器时才由正式命令创建。图目录导航不创建图、不改作品或历史。图选择、缩放、相机与浮窗几何属于视图状态。

切换 UI 标签时，编辑器按项目和文档分别记住所选的图。只编辑另一份文档的内容时，原标签的选择会保留。切回后重新读取当前版本，旧目录选项不能切换当前图。项目恢复或资源目录发生变化时，编辑器会重新确认可用的图。

「UI 资源组合」以授权 UI 资产为来源插入实例；公开构造参数和内容槽经正式资源合同读取。挂入内容保留调用方身份。Logic 中从层级拖入控件或用「添加到蓝图／获取值／获取文本」菜单建立绑定，读请求按实际控件能力和敏感值边界展示。删除目标的同一命令移除目标映射，保留可由 Undo 恢复的引用关系。见[UI 前端](../../../frontend/ui/README.md)和[领域操作](../../../editor/ui/README.md)。

## 场景、预设件与导入

Scene 和 Prefab 各有内容与 Logic 表面。Prefab Logic 编辑定义资产而非场景里的投影对象；从逻辑页显式创建或打开就绪图。可编辑项以实际领域命令与当前权限为准。示例：在 Scene 里通过右键创建相机、Mesh、Curve 或灯光；相机可带轨道、平面漫游或自由飞行控制器，创建不自动设为主相机。Scene 预演优先使用有效主相机，没有指定时取最后呈现的编辑视角；这个后备不保存。存在但失效的主相机不回退。变换 Gizmo、层级和属性表单共用正式编辑边界。参见[场景编辑合同](../../../editor/scene/docs/scene-editing.md)、[属性稳定性](scene-inspector-stability.md)及[Scene 显示设置](scene-display-settings.md)。

「导入 GLB…」一次事务导入自包含 GLB 的模型、材质、纹理、动画与 Prefab；不要求已打开场景。支持外部依赖的 `.gltf` 导入使用平台提供的有界文件入口，不把相对依赖当任意本机路径。导入成功后选中新 Prefab；放置是下一步独立操作。将可用的 Prefab、Gaussian 或 `.fx` 从资源浏览器拖入可编辑的 Scene 视口，按来源身份创建场景实例，不替换资源本身。导入的材质在默认文档工程中是只读资源；其它会话的材质编辑入口见[材质作者表单](../../../frontend/asset_preview/docs/material-definition-inspector.md)和[Draft 输入合同](material-draft-input.md)。

### 3D 视口操作

场景、预制件、模型、粒子特效和材质球共用视口导航。中键拖动环绕，`Shift` 加中键拖动平移，滚轮或 `Ctrl` 加中键拖动缩放。macOS 触控板用双指拖动环绕，加 `Shift` 平移，加 `Ctrl` 或 `Command` 缩放。`Option` 加左键拖动也可以环绕。

`Home` 查看全部，小键盘 `.` 聚焦选中。小键盘 `1`、`3`、`7` 分别切换前、右、顶视图，加 `Ctrl` 切到相反方向。小键盘 `5` 切换透视与正交。使用反引号键 `` ` `` 可打开视图菜单。

聚焦视口后，对允许编辑的对象按 `G` 平移、`R` 旋转、`S` 缩放。按 `X`、`Y`、`Z` 锁轴，同一轴再按一次使用局部轴，第三次解除约束。锁轴时视口用红、绿、蓝线标出 X、Y、Z 方向。平移和缩放时可以用 `Shift` 加轴键约束到另外两轴组成的平面。可移动指针实时预览，也可直接输入距离、角度或比例。选中对象移出画面后，仍可直接用快捷键和数值变换。左键或回车确认一次，`Esc` 或右键取消本次变换。

## 图片、模型、特效与声音

- 在项目浏览器选择「创建特效」得到含一个粒子系统的 `.fx`。打开资源后，从左侧活动栏或「视图 → 特效层级」进入。在「+ 粒子系统」或「+ 烟火模拟」中添加独立系统。同一特效可以包含多个系统，也可以删除全部系统。切至蓝图时层级保留浏览和选择功能。
- 选中粒子系统可新增发射器。路径、锚点和纹理槽由特效共享。选中全局节点可设置三轴风力，同时影响弹道粒子和烟火。选中烟火模拟可添加发射器、力场和碰撞体，在特效属性中调整模拟、火焰、烟雾、燃料、照明、渲染和网格参数。选择预设后点「从预设新建烟火模拟」会保留其他系统。
- 在「烟火模拟 → 模拟与运动」选择锚点。让上升火星的粒子发射器和营火共用一个锚点，即可同时跟随同一实体。将该特效绑定至 Scene 或 Prefab，设置锚点目标并确认。在场景中播放或启动运行，分别观察各实例。可用[营火与飞火](../../../examples/particles/07_campfire_sparks.fx)验证。
- 特效层级中火焰图标表示烟火模拟，散射粒子图标表示粒子系统。选中烟火模拟后勾选「照亮场景」，再调整「照明强度」。在 Scene 预演或运行中，火焰周围的 PBR 模型会随火焰变亮、变暗和变色。在「视图 ▾ → 显示设置」勾选「方向光与火焰阴影」可查看模型随火光变化的投影。关闭该开关保留火光，关闭「照亮场景」可单独查看火焰。纯色和无光照模式不显示受光变化。
- 共用时间轴支持播放、暂停、逐帧和定位。「熄火 / 点火」、砖块和字段调试只影响当前烟火的预览。勾选系统启用状态会改变作品。属性编辑可先预览，点击应用后提交一次项目命令，保存项目后可重开。

- 窗口失焦只中断正在编辑的字段、曲线、时间轴拖动和视口变换。已经加入草稿的系统、参数及局部撤销记录会保留，不会自动应用或保存。要放弃整个草稿，请使用「取消草稿」。
- 特效文档切换页签时，保留已编辑但尚未应用的参数、结构、局部撤销记录和对象选择。切回时仅在原文档和资源正文版本仍匹配时恢复。切页不会自动应用或保存，关闭文档前请先应用需要保留的修改。

- 粒子蓝图中选择发射器后，可直接点「获取引用」。选择操作后点「添加操作」，再把引用连接到对应的目标引脚。仅切换下拉选项不会创建节点。
- 特效资源页的「蓝图」在确认无图且项目可写时创建空图。已有图照常打开。内置粒子和烟火可在「试跑当前图」后切换到「显示运行画面」，查看蓝图控制效果。见 [特效蓝图首版验收](../../../docs/architecture/fx-blueprint-first-pass.md)。

- 图片单击使用临时预览页签，双击或 Enter 固定。画布聚焦时 `F`／Home 适应，`1` 原始大小，`+`／`-` 缩放，方向键平移，`Q`／`E` 旋转，`B` 切换背景。支持静态图片及 HDR 显示；部分多帧格式只预览首帧，部分压缩格式仅支持二维基级。参见[图片资源浏览器](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/image-resource-browser-plan.md)和[渲染合同](../../../render/docs/raster-images.md)。
- 文件菜单的「导入图片」可多选（至多 32 张、单文件 64 MiB、整批 128 MiB），用选择时的授权项目和目录执行一次命令。「导入 HDR 纹理」是另外的纹理及来源记录入口，不能与图片的 HDR 显示混为一谈；见 [HDR 作者入口](../../../editor/scene/README.md#hdr-纹理导入)。
- 文档工程将图片和高斯模型（`.splat`、`.ply`、`.ksplat`）的原始文件作为资源导入。文件选择器的输入检查通过后，项目仍会核对权限、目录和资源预算，每个资源最多 48 MiB。导入不会替其他文档保存尚未发布的修改。
- 模型有独立层级、材质槽和动画片段面板；隐藏模型节点只影响该预览。参见[模型预览器](../../../frontend/asset_preview/README.md#模型预览光追)和[材质预览器](../../../frontend/asset_preview/README.md#材质预览)。Gaussian 预览不使用普通 PBR 重照明。
- `.fx` 资源页提供播放、定位、逐帧、速度及路径辅助线；场景工具栏接入导入和绑定。发布的是当前支持的特效资源，不执行外部 DCC 的原生特效图。参见[特效验收作品](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/courseware-effects-acceptance.md)。
- 从「文件 → 导入声音…」或项目浏览器右键「导入资源…」导入 WAV、MP3、OGG（每批最多 8 个）；右键目录导入到该目录，右键资源导入到其所在目录。Web 及 macOS、Windows 和 Linux X11 桌面端也可将声音文件拖到项目浏览器的目录或资源区空白处，空白处使用当前目录；拖放同样整批校验，不会只导入其中一部分。将资源拖入 Scene 生成声音来源。试听与项目运行互斥，不写作者状态；Web 需要实际浏览器输入激活音频。见[音频作者入口](../../../editor/scene/README.md#声音作者入口)及[音频示例](audio-stage12-acceptance.md)。
- 特效中将声音拖入「资源槽 → 声音」新建声音对象，拖到已有对象上只替换该对象的资源。选中对象可试听并设置初始音量和循环。切到「逻辑」，从层级把具体声音拖入蓝图，再从引用的输出引脚拉线搜索「播放声音」（Play）或「设置声音循环」（Loop）等[声音节点](../../../player/docs/effect-blueprint-properties.md#声音)。每个命令都需连接声音目标；仅绑定不会播放。要与 Timeline 同步，把事件轨的执行引脚接到播放节点，移动事件关键帧即可调整触发时间。

## 运行与调试

| 命令 | 冻结的来源或作用 |
| --- | --- |
| 运行项目 | 读取项目 `main`，冻结入口及完整授权依赖；可从文件菜单设置或清空主入口。 |
| 预览当前资源 | UI 布局交互、Scene 行为预演或 Prefab 定义预览。Scene 预演不允许全局场景切换命令。 |
| 测试当前界面 | 冻结当前 UI 和其蓝图，不要求项目主入口。使用[测试浮窗](ui-test-window.md)，关闭或停止回收运行实例。 |
| 触发此事件一次 | 事件节点右键，零参数事件可通过临时 Host 执行；参数化事件使用完整 UI 测试。 |
| 试跑当前图 | 冻结指定所属资源、Definition、Graph 和作者版本。独立 Blueprint 使用占满工作区的只读调试画布显示冻结的当前图。启用的键盘、鼠标和手势事件继续接收实际输入。 |

独立蓝图试跑包含 UI、Scene 或 Prefab 依赖时，工具栏提供「显示运行画面」和「显示调试画布」。运行画面显示本次试跑实际挂载的界面或场景，支持运行后新增的挂载。切换保留同一个运行实例，输入只交给当前画面。

在蓝图工具栏选择「调试当前图」，或在「运行」菜单选择「调试项目」。暂停、继续、单步和停止操作位于工具栏。右侧「调试」有变量、监视、堆栈、断点和现场五个页签。展开变量分组查看当前作用域的值，监视区可以添加运行时提供的引脚。即使调用帧已经返回，也可以选中并移除旧监视项。查看故障现场时，先在「堆栈」选择调用帧，再到「监视」添加该帧在故障发生时已缓存的引脚。已完成或已取消的调用不能新增历史监视，也不会用实时值补齐。

在「堆栈」选中调用帧，点「定位选中帧」查看该帧位置。「现场」里的轨迹、故障、等待各有自己的定位按钮。轨迹按当前显示的记录定位，包括默认选中的末条记录。定位只打开本次运行的冻结源码，不切换作者图，也不借用其他页的选中位置。

调试当前图时，变量树会在事件结束后继续显示该实例的值。发生变化的可见值以强调色显示「旧值 → 新值」，连续运行时保留约两秒，单步时保留到下一次暂停。比较以面板观察到的快照为准，隐藏内容不会展开。手动选择的历史现场保持只读。自动显示的故障现场在同一实例有新调用结束或调试器再次暂停时返回实时视图。

Set 的数据输出仅在本次调用已经执行该节点后有效。若启动和按键两条执行线共用一个打印节点，打印当前变量值时可将数据输入接到 Get。若只想在按键时打印，就只把 Set 的执行输出接到该打印节点。

独立蓝图试跑时，用标题栏右上角的底栏和右栏图标分别切换「输出」和「调试」。运行工具栏的「继续运行」后有「步过」「步入」「步出」和「重置」。调用停在调试位置时可以单步执行。「重置」重新准备并运行同一张图，沿用个人断点。画布用绿色边框标记最近完成执行的节点。命中断点时，用黄色边框标记当前暂停位置。

调试暂停时按 `F10` 步过当前节点。特效试跑中，「显示运行画面」与「显示调试画布」共用一个冻结实例。运行画面内，左拖旋转，中键或 `Shift` 加左拖平移，滚轮缩放。断点暂停时，相机可继续操作，点「推进 1 帧」让特效前进 1/60 秒，蓝图保持暂停。切到运行画面后步过节点会停留在该画面。

在特效层级中选择对象可查看只读静态属性，并高亮当前图内对应的引用节点。选择未绑定对象会清空节点选区。反向选择引用节点也会切换到对应对象。试跑中被覆写的对象显示「⚡ 蓝图控制中 · 定位节点」，点击后会在冻结画布定位对应引用。

试跑画布沿用编辑态的右键拖动、滚轮缩放和触控板导航。在空白处或节点上短按右键，绑定的 InputEvent 都在松开时收到 Pressed 和 Released。右键拖动只平移视图。要在试跑画布上切换断点，选中节点并按 F9，也可以在「调试」面板管理个人断点。

运行视图显示冻结来源，并提供暂停、继续、终止；作者页签或作者修改不会替换正在运行的冻结代码。输出控制台隐藏时继续采集，停止后仍可复制输出；屏幕消息和日志按 PrintString 的独立开关路由。调试从真实 Run／Owner／Invocation 读取栈、局部变量、Pin 监视与轨迹；私有值需单独授权，不能用作者画布状态替代运行结果。见[调用现场](../../../docs/architecture/blueprint-debug-inspection.md)、[跨实例调用](../../../docs/architecture/blueprint-debug-calls.md)和[个人断点](../../../docs/architecture/blueprint-personal-breakpoints.md)。

## 专题验证

从仓库根目录执行[验证矩阵](../../../docs/development/build-and-test.md#验证矩阵)的文档、Desktop 或 wasm32 门禁；选用本次涉及的实际功能验证。下面是额外的本地工具，不是默认产品模式：

| 用途 | 入口与限制 |
| --- | --- |
| Scene 演示项目 | `scene-demo`；Desktop 为 `CELL_SCENE_DEMO_PATH` 指定尚不存在的 `.cell` 路径；Web 需加 `--features scene-demo`，用 `?cell-scene-demo=create` 启动。重开已有工程时移除该参数。 |
| 3D 与课件生成 | `three-d-acceptance` 下的 `cell_3d_acceptance`；见[内燃机 3D 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/engine-courseware-3d-progress.md)、[课件交付检查](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/petrol-engine-courseware-delivery.md)和[参考图特效](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/engine-effects-reference-redesign.md)。 |
| 图片浏览生成 | `cargo run --locked -p cell_editor --features image-browser-acceptance --bin cell_image_browser_acceptance -- /tmp/ImageBrowserAcceptance.cell /tmp/ImageBrowserSources`；输出位置互相独立且不能已存在。见[图片验收](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/image-resource-browser-validation.md)。 |
| 音频生成 | `audio-demo` 下的 `cell_audio_demo`；运行、听觉验证与局限见[音频验收](audio-stage12-acceptance.md)。 |
| 内存与规模诊断 | `read-scale-benchmark`、`allocation-observation`、`allocation-diagnostics` 的测量范围见[读取侧对照](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/read-amplification-acceptance-2026-10-24.md)及[分配热点](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/ui-allocation-hotspots-2026-10-24.md)。这些功能不改变工程格式或保存保证。 |

历史交付记录保留各自源码、平台和作品输入范围：例如[编辑器回归 R32](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-regression-r32.md)、[嵌入行为](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/embedded-blueprint-implementation-progress-2026-09-29.md)及[调试实施](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-debugging-implementation-2026-10-11.md)。不能用其中某次验收代替当前版本的窗口运行。字体准备失败、渲染任务取消等恢复边界见[运行性能实施](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-runtime-performance-progress.md)及[渲染整合](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-progress.md)。
