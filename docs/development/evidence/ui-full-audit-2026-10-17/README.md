# UI 全链路走查与分阶段修复（2026-10-17）

本轮基线为 `c4a89552` 加前一轮工作树补修，后续修复按阶段独立提交。
当前已完成本轮已确认缺陷的分阶段修复与 Native 场景验收。材质恢复独立提交为
`341b65cb`，同源 UI 侧栏索引清理为 `fd1b5ba6`；最新 e712078e05 引擎已完成
Project Browser 图块/列表、拖动条、属性 Draft 取消与材质集成复验，详见末节。
下文锁屏与磁盘授权等待段落保留当时状态，不能视为当前已通过或当前仍阻塞的结论。
原始生成物位于 `/Volumes/App/codex/cell-ui-full-audit-2026-10-17`，
原始日志/测量数据的大小与 SHA-256 见 [artifact-hashes.json](artifact-hashes.json)。

## 范围与证据标准

- EUI Scene 更新、布局、浮层、Retainer、最终/base mesh 缓存资格。
- 组合控件同值更新、Paint/Layout 分级、活动/完整子树、控制台、日志与视图生命周期。
- Editor 声明页/属性/资源预览、隐藏页投影、文档关闭与共享所有权。
- CPU prepared image、geometry delta、GPU 上传/预算/恢复、macOS AX 身份映射与图标缓存。
- 组件实验室全部13页，两轮路由；观察空帧、无命中指针移动、活动/保留节点与实际 mesh。

只把可复现失败或明确源码生命周期链列为已确认。正常动画、共享图集追赶、在途 pins、
必要比较副本与有预算缓存不因名字中带 cache 就删除。性能计数与耗时区分；CPU 路径、
GPU 像素回读、Native 窗口及 Web 浏览器分别报告。本轮不是完整安全审计，不能推导不存在其他缺陷。
作品正文、Draft/Command、权限、Revision、保存及 Undo 权威不变。

## 已实现的阶段

| 提交 | 已确认问题及修正 |
| --- | --- |
| `743cc6cf` | 完全 clip 外图片仍保留来源、占用4096槽并触发准备；先按旋转后保守 AABB 剔除。空→相同非空 mesh 恢复时补回 active counts/painter plan；相同 buffer delta 不再整段复制。 |
| `7b376326` | macOS AX 身份映射只增不删；按完整当前语义树清退退休节点、阈值收缩容量、NodeId 单调不复用。屏外可访问节点保留。 |
| `d058e244` | 微小图标未超像素预算却积累大量元数据；现有 LRU 同时受4096条目及原字节预算约束，保留失败原子性和调用方持有的旧 Arc。 |
| `0f0f4921` | 每次布局重复准备浮层、快照布局后缓存资格过期、Tab 视觉变化升 Layout、屏外 Retainer 债引起无视觉重绘；修正失效分级及资格。稳定最终组合复用同一 Arc，显式事件 Paint 仍按真实所有者生效。 |
| `e9da64cf` | 组合控件同值/纯视觉更新升 Layout、隐藏分栏推进帧、重复 pin 改顺序、隐藏 sash 留拖动状态、历史缩容后游标越界、日志重复过滤排字、Explorer 滚动条误触资源拖动及遗留 Layout；逐项窄修正。 |
| `2bc40987` | 稳定授权图片投影重复进入 mutable 路径；特效相同完整时间样本重复求值。只在来源/元数据/时间样本实际变化时更新，权限退役与错误路径继续生效。 |
| `ca1023cc` | 关闭真实蓝图文档后 sidebar 共享句柄仍保留展示快照；真实 Document 显式采用最后 Canvas 生命周期。通用 sidebar-only Views、多 Canvas、独立嵌入视图原契约保留。 |
| `d6da244f` | 声明/嵌套属性/行为复用库同值重复投影与定义深拷贝；readonly 比较后才更新，隐藏页延后展示但继续消费回执，使用有资格的共享 Arc。禁用/越界 Select 值先规范化再比较。 |

诊断与详细资格见 [EUI 核心](eui-core-report.json)、[最终组合](eui-composition-report.json)、
[组合控件](components-report.json)及 [Host/Frontend](host-report.json)。这些分工报告保留创建时的局部状态；
最终门禁以本页为准。

## 同输入对比

| 测量 | 修复前 | 修复后 | 范围 |
| --- | ---: | ---: | --- |
| 13页×2轮×8次无命中指针移动，输出内容相同但 mesh_changed | 208/208 | 0/208 | 实际 UiShowcase update + process_frame，消费方持有上一帧 Arc |
| 上述移动复用同一最终 mesh Arc | 0/208 | 208/208 | 完整几何、绘制顺序、图集映射及图片来源比较在计时外完成 |
| 上述移动 Layout 次数 | 0 | 0 | 修复针对重复 mesh，不虚报原来存在 Layout |
| 各路由8空帧的 mesh_changed / Layout | 0 / 0 | 0 / 0 | 活动动画另记；两轮保留 Widget 数均1155，无路由累积增长 |
| 5000次完全 clip 外图像消耗图片槽 | 4096并耗尽 | 0 | 另有2张部分/旋转可见图仍输出2图片、8顶点、12索引 |
| 空 mesh 后恢复相同 geometry | 空白，active counts 为0 | 恢复可见红块 | Apple M4/Metal 实际像素回读，mesh buffer 上传0字节 |
| 131072个合法微小图标键的净 Rust heap 增量 | 42205192B | 2031624B | 固定4096个合法来源、1×1至1×32，调用结果 Arc 立即释放 |
| 上述缓存驻留条目 | 131072 | 4096 | 来源未超原预算；像素与元数据区别见图标报告 |
| 同完整时间样本重复1000次的特效 evaluate 总次数 | 1001 | 1 | 小型 Debug CPU fixture；不是 Native 帧耗时 |

[完整计数和耗时](showcase-comparison.json)、[图标内存方法与权衡](icon-memory-audit.md)。
图标数字是当前尚未释放的 Rust 分配请求差值，不是 RSS，也不含进程全部内存。
屏外图片的 Arc strong count 4097 表示共享引用，不是4096份像素复制。

本轮 Debug CPU 指针样本 p50 为3.648→4.515ms，p95 为7.416→19.963ms，采样期间存在并行构建和测试。
原始耗时确实增大，应保留而不能选择性省略；当前只能确认无效工作数量减少，不能证明端到端延迟改善。
后续需在安静机器上完成成对 Release 测量及实际窗口滚动验收，检查是否仍有真实回退。

## 已通过的验证

| 门禁 | 实际结果 |
| --- | --- |
| 环境/LFS | check_environment 通过 |
| EUI 完整库测试 | 649通过、0失败、1既有忽略 |
| eui_components 完整库测试 | 313通过；最终 Explorer 补修后定向17通过（不是声称重新跑完整314项） |
| Blueprint Frontend 完整库测试 | 237通过、0失败、2既有忽略 |
| Asset Preview 完整库测试 | 182通过、0失败、11既有忽略 |
| graphics / Native Host CPU | 53 + 49通过；5个既有显式 GPU 入口默认忽略 |
| render image_raster 实际 GPU | 5通过；Metal 像素回读、屏外图片不增加上传、RGBA/SVG预算与在用保活 |
| icons builtin/test-fixtures | 44通过、0失败 |
| Editor 集成定向 | 21通过；隐藏声明/复用库、保留表面、真实 Scene 滚动输入和缩略图兴趣等 |
| 表单规范化补修 | author_members/slot_inspector/form_projection 17通过；修复前同输入回归失败 |
| UiShowcase 常规 | 37通过、1显式全页走查忽略；显式全页走查单独执行1通过 |
| 共享/Web 编译 | cell_editor + ui_showcase 的 wasm32-unknown-unknown 检查通过；不是浏览器验收 |
| Pathtrace feature | cell_editor --features pathtrace 检查通过；不是光追窗口验收 |
| Release 验收包 | 构建完成；codesign --verify --deep --strict 通过 |
| 静态门禁 | check_docs、workspace_dependencies --check、cargo fmt --all -- --check、diff --check 通过 |

未把忽略测试计为通过。此次没有重复运行整个 workspace/all-targets，也没有实际 Web 浏览器交互。
完整已通过门禁不因收尾文档更新重复扩大；最终文档/格式检查再执行。

## Native 验收和保留边界

最终包：`/Volumes/App/codex/cell-ui-full-audit-2026-10-17/accepted-apps/Cell Editor.app`，
独立 bundle ID 为 `dev.cell.ui-full-audit-1a7f`。启动指向独立可写 QA 副本 `UIAuditQA.cell` 和专用用户数据目录，
不会覆盖原 QA 项目。二进制 SHA-256/环境见 [包记录](native-bundle-provenance.json)，
Release 构建时工作树源码哈希见 [source-hashes.json](source-hashes.json)。该包包含明确记录的前次未提交补修，不能按纯 HEAD 包解释。
包构建完成后的 StatOverlay 库层补修不在此二进制内；CellEditor 无该控件调用方。该项须以独立测试及后续重建验收为准。

最终签名后重新调用电脑控制工具，仍返回 `The Mac is locked and automatic unlock could not unlock it.`。
因此实际 Project Browser/属性面板滚动、材质切换、页签关闭重开、焦点和浮层视觉验收尚未完成；
不能宣称“实际交互不卡顿”。已请用户手动解锁；前次待 Native 验收的补修继续保留未提交状态。

解锁后的验收顺序：同一 QA 项目打开材质并滚动属性，切换材质；Project Browser 大目录图块/列表与滚动条；
蓝图函数/变量/行为复用页隐藏恢复与 Draft；UI/Scene 本地 Logic 切换及取消；页签关闭重开、控制台历史/日志和浮层；
记录空闲窗口刷新及同输入 Release 帧时间。通过后再提交前次补修和实际运行证据。

审阅后保留的明确边界：

- AX 全树转换仍可能有 O(N) 成本。后续应以语义 generation 产生精确变更信号，不能裁掉辅助技术需要的屏外节点。
- 图标4096条目限制是内存与冷工作集重新光栅化之间的权衡；本次冷准备耗时没有改善。
- GPU 预算缓存、在途 pins、必要 CPU 比较副本和共享图集版本追赶均保留原职责。
- ProjectController 有意保留最后一个 Blueprint 快照以便快速重开，是有界单槽缓存。
  本轮释放的是 View/Sidebar 的额外引用，不能据此声称进程所有 graph Arc 或 RSS 已归零。
  UI、Scene、Prefab 嵌入 Document 的实际所有权复核见 [生命周期审阅](embedded-lifetime-review.json)。

## 收尾补修：统计浮层宽度的真实布局债

组件报告的未复现候选已进一步用公开 API 和真实 HBox 自动尺寸父布局确认：
`style_mut().width = 400` 后 preferred width 为400，bounds 却停留252，Layout 为0；
无关窗口 resize 才使 bounds 更新。这是库 API 缺陷，当前 CellEditor 未调用 StatOverlay；
内置 Console 只更新统计值，未动态改 width。

修正仅在 StatOverlay 记录最近实际 layout 消费的 intrinsic width。宽度差异报 Layout，
layout 后消费；mark_clean 只清 Paint，不吞几何债。不能拿受限 bounds width 比较，
否则父宽300、首选宽400时每次统计刷新都会误重排。颜色/间距/数据仍为 Paint，同值统计为 Clean。

StatOverlay 组件5项通过，新增真实 Scene 回归覆盖父宽800和受限300、宽度立即生效、
颜色/数据/同宽赋值零 Layout，以及 mark_clean 后仍保留未布局宽度变更。
该项追加源码补修不在先前 Release 包内，Native 验收与重新构建仍按前述阻塞边界处理。

补修调用方 `cargo test --locked -p cell_eui_console --lib` 15通过，0失败；
最终 `cell_editor + ui_showcase` wasm 检查再次通过。格式与文档检查通过。
[补修前后数据、源码哈希及门禁](stat-width-supplement.json)；该补修作为独立阶段提交。

## 解锁后的重建及当前 Native 阻塞

用户已确认解锁，电脑控制工具的应用清单、AX 和窗口截图均恢复正常。
按 `1889acb0` 加原待验收工作树补修重新执行正式打包，Release 构建9分00秒完成，
深度严格签名校验通过；**这次包已经包含统计浮层补修**，替代上文较早包的版本边界。
最新记录见 [重建包](unlocked-bundle-provenance.json)。

另准备了只负责设置 QA 环境及重定向日志的外层启动器；内部保留完整签名的原 App，
Editor 二进制 SHA-256 与正式 Release 逐字节一致，外层深度严格签名校验通过。
见 [采样包记录](instrumented-native-provenance.json)。此启动器只在本机生成物目录，不修改正式源码。

预验收实际观察：窗口已经显示，但正式 automation state 返回 `project:null, pending:true`；
文件打开调用停在系统授权等待，macOS TCC 日志明确记录新应用对
`kTCCServiceSystemPolicyRemovableVolumes` 的授权请求及 prompting。
独立 QA 项目在 `/Volumes/App`，新 bundle 身份需要系统磁盘访问授权。
已单独向用户说明权限范围比单个 QA 文件夹更广并请求确认，尚未替用户授予该权限。
因此尚未产生有效的项目内滚动、材质切换或安静机器 Release 帧时间结果。

重复的两个无窗口启动器已退出；尚未打开项目、没有作者写入的旧预验收实例 PID61680
已通过活动监视器精确核对 PID 后退出，终止状态由进程表复核。原用户 Cell 窗口保留。
最终采样必须启动新版本，不能复用上述旧进程。

原待验收补修的独立只读复核未发现阻塞代码缺陷，见 [复核记录](pending-native-review.json)。
这些源码继续保持未提交，直到真实 Native 交互验收完成。
当前等待的是 macOS 磁盘访问授权，锁屏阻塞已解除；不把预验收启动和源码复核当成交互通过。

## 继续实机走查：组件库残留布局债

磁盘访问已获用户授权，独立 Native QA 已正常运行。较早段落中的锁屏/授权等待是历史状态。
后续实机发现 UI 设计页的组件库没有完整消费实际 paint 的清理，滚动 Project Browser 时
残留的 card/search/collapse 脏状态被放大成全局 Layout。修正按实际 render 消费清理，
未绘制的隐藏子树保留债；固定几何的视觉变化为 Paint，过滤和尺寸变化仍为 Layout。

独立 Release 包中的热滚动复测：真实 UI Button 选中、组件库和属性同时显示，
53资源导入目录 List，6次滚轮输入产生12帧、6变化帧，Layout=0，
变化帧 UI 中位数2.8475ms、最大16.586ms。旧包同组合为7变化帧、7次Layout、
变化帧中位数10.314ms；历史与当前样本不是严格成对顺序实验，不能据此保证恒定帧率。
[独立包与版本范围](palette-native-provenance.json)、[当前冷/热帧数据](palette-native-frame-summary.json)。
前端完整167通过、1既有忽略；Host真实UI/Scene输入、隐藏表面、titlebar取消等7通过。

首次资源加载另有10个无输入 Layout，所有滚轮输入帧本身 Layout=0；
这是缩略图完成触发的另一条刷新链，仍在修正。材质连续切换还发现持久Busy错误，
也在独立修复。因此本阶段只交付组件库残留债修正，整轮Native验收尚未结束。

## 屏外普通图元的 CPU 剔除

补齐普通填充、采样quad、analytic圆角/阴影、闭合描边和字形的保守clip剔除。
按实际发出的外缘判定，保留局部相交、AA/阴影外延、无clip捕获和异常坐标的原路径。
不按Widget bounds跳过子树，不裁掉文本语义或可访问节点。

9个完全屏外图元案例原有60顶点、198索引、2字形，现均为0；
原CPU payload4256B、按现有GPU顶点ABI计算的stream5464B均归零。
这些是固定fixture的计数，不是整个编辑器GPU耗时或进程内存结论。
[实现范围与回归](primitive-clipping-audit.md)、[前后原始计数和验证](primitive-clipping-report.json)。

graphics64通过，Metal image_raster5通过，最终EUI649通过/1忽略、components315通过、
UI frontend167通过/1忽略、Host7通过、Editor+Showcase wasm检查通过。
Select旧测试错误假定屏外60字符仍全生成glyph，已调整为检验可见字形与独立箭头；
完整文本和语义值仍保留。真实Native已检查UI层级、属性、资源列表显示和滚动；
前述冷缩略图重复Layout仍单独处理，不能由本阶段推导整轮验收完成。

## 活动表面、状态栏与缩略图 GPU 回执

原待实机补修现按独立阶段交付：UI/Scene Layout与Logic表面只汇总活动子树失效，
隐藏子树保留更新债，切换时取消旧捕获/焦点；固定footer同文字不失效、变化只Paint，
导航轴hover在固定位置局部居中；GPU缩略图结果只同步Browser兴趣与像素。

真实Native已检查Scene/Layout/Logic切换、UI/Layout/Logic恢复、
函数/变量Draft隐藏恢复与取消、页签关闭重开，以及Browser图块/列表滚轮和拖动条。
较早包的Scene滚轮12帧/6变化帧Layout=0，变化帧UI中位数3.7725ms；
列表12帧/6变化帧Layout=0，中位数1.350ms。
Scene空闲19.646秒、调试暂停空闲21.569秒均0帧/0上传/0present。
这些历史采样来自d8faa5e6引擎，最新组件库补修包的独立热滚动结果见前述阶段，
不能混作同一二进制的严格前后实验。

最终相关Host7项、components315项及共享wasm检查通过；
保留表面回归覆盖隐藏债/捕获焦点、titlebar Draft取消与已派发写入保留，
真实Input Collector回归检查UI/Scene各6滚轮帧0Layout且作品权威不变。
冷图片/磁盘缩略图完成触发的另一路全局刷新仍在修正，材质Busy仍待独立验收。

## 九宫格、一般路径与内层阴影裁剪补齐

进一步确认完全屏外九宫格仍发16顶点；一般polygon/AA/open stroke仍追加屏外mesh。
保持原几何算法及输入验证，仅按实际外缘决定是否追加，保留急角miter、Round cap、
部分相交、无clip捕获与异常坐标原路径。

还确认polygon与混合圆角阴影丢失Renderer当前clip。ScrollView最后补外层viewport
会掩盖普通案例，更窄的内容clip仍被突破；现把当前clip传递到阴影填充与blur环。
真实ScrollView内层clip、offset0/10、部分/完全屏外共8组回归通过，
完全屏外不输出mesh，部分相交的原几何与顺序保留并使用正确clip。

graphics完整68通过，EUI完整650通过/1既有忽略；实际Apple M4/Metal原5项加新阴影
像素回读共6通过。新回读确认clip内白、clip外黑，完全屏外mesh、提交三角形、
mesh上传字节均0。此为库正式Renderer路径的运行验收；整合Cell新包仍正在构建，
不将它等同全部面板实际交互通过。
[详细审计与内存权衡](clip-followup-audit.md)、[计数、门禁与原始日志哈希](clip-followup-report.json)。

## 最新整合包与尚未结束的 Native 验收

原构建被源边界补修及随后会话中断停止，未把中断包计为通过。
最终整合 Release 重建7分17秒完成，深度严格签名通过；
[最新包来源](complete-native-provenance.json)记录实际273c29799e引擎，
包含尚未提交的冷像素分流和材质Busy补修。生产冻结后只改了cfg(test)回归文件，
没有再改生产代码；实际运行的包不是早先e02或d8引擎。

[当前分层门禁与未通过项](native-partial-status.json)：
新包UI Design+真实Button属性+组件库+53资源List冷滚动123帧，记录的update Layout=0；
热滚动12帧Layout=0，但保留42.509ms峰值，期间另一个本机任务wasm-bindgen约94% CPU，
不能把此时延作为安静机器的严格对比，也不能擅自归因该峰值。
中文粘贴Draft经滚动保留，Escape恢复“按钮”；前后作品查询快照逐字段完全相同，P7/D1、dirty=false。
紧接的拖动段83帧含1个未定位Layout，尚未完成完全稳定状态下的重复拖动，
[只读边界复核](native-layout-review.json)未确认生产缺陷，也未把该样本删掉。

窗口随后多次Occluded，电脑控制工具返回noWindowsAvailable；
已请求用户把Cell UI Audit Final置前，不绕过系统锁屏或修改安全设置。
因此新包的材质首图、连续切换、属性和稳定滚动、空闲刷新最终验收仍未完成，
本轮不能宣称全部交互已通过，也未提前提交剩余两项生产补修。

已完成的独立证据：[冷像素完整同输入回归](cold-preview-projection-evidence.json)、
[材质17/186项及Metal2项](material-busy-result.json)、
[材质资格独立复核](material-busy-independent-review.json)。
基础来源的12.7–16.1ms、Busy解除后129.7ms是受控Core fixture时间，不是Native首像素。

## 材质阶段：置前后的实际验收通过

用户确认置前后，273c29799e新引擎实际双击M01材质已显示球体；
Housing先显示明确标注的真实作者基础参数球，随后自动升级为4贴图完整作者来源，未按Retry。
连续9次资源Pick、Housing.001回访、深层纹理Select打开/Escape均正常；
Housing.001短暂“正在读取”不是Busy错误，随后实际截图及AX均为4贴图作者材质。
GUI关闭该页签、正式view激活重开后仍正确显示。

完整属性滚轮20帧、变化15帧，记录Layout=0，变化帧UI中位数1.263ms/最大2.844ms；
属性滚动条拖动3帧，Layout=0，中位数4.342ms/最大6.437ms。
91.259秒及75.180秒两段稳定空闲均0更新、0上传、0present。
作品查询P7/D0、dirty=false。
[实际交互、原始片段和边界](material-native-acceptance.json)。
首次截图在双击开始约1.931秒时已显示材质；此数含工具双击/截图开销，
不作为像素真正出现时刻。独立Core资格计时及Metal像素回读继续与Native截图区分。

材质生产补修作为独立阶段提交，Project Browser拖动的一次Layout继续独立核查，
本段不据此宣称整个UI走查已全部结束。

## UI 侧栏同源绑定的结构索引清理

在获取 mutable Scene 入口前比较确切共享来源。重复绑定同一 Rc 时，
原本 Layout 和 mesh 已为0，但仍使结构索引失效并访问2个节点；修正后访问0节点。
真实来源替换、旧输入清退、搜索焦点转交保留原路径。前端完整168通过/1既有忽略；
273c29799e实机已打开并操作UI层级、组件库与属性。该项独立提交，
不把它解释成另外一次取消读取Layout的原因，也不声明独立Native耗时改善。
[定向前后证据](sidebar-binding-evidence.json)。

## 冷像素完成及取消排空：最终阶段验收

普通PNG与磁盘模型缩略图完成仅携带像素展示分类，Host先消费作者回执，再只更新实际
图片画布／Browser／固定页脚。进一步用真实TaskHost取消复现generic通知的1次全局Layout；
纯图片／缩略图取消排空现也分流。其它读取lane、真实model变化或本轮观察到的来源／PR／
scope变化仍完整同步；只比较已有Arc／标量／Copy scope，不增加目录或元数据扫描。

真实冷完成同输入回归1→0 Layout；真实取消Image和Thumbnail各1→0 Layout。
外部正式CreateFolder实际Applied后，retry更新image scope而document_revision不变，
保持full同步的保护回归也通过。最终6项串行通过，Image来源／权限16项、Thumbnail16项、
mixed分类1项通过；Draft夹具保留真实Browser可见性、焦点、来源稳定及新像素到达断言。
[取消机制、完整命令及中间失败](native-layout-cancellation-fix.json)。

新整合Release耗时12分33秒，深度严格签名通过，实际引擎SHA为e712078e05f3。
该包基于fd1b5ba6及本阶段未提交源码构建，冻结生产哈希与最终工作树一致，
不是把先前273c包的结果冒充本阶段新包。[新包来源](cancel-native-provenance.json)。

同一独立QA副本、2880×1800窗口，UI组件库和真实Button属性同时可见：

| 实际交互片段 | update帧数 | Layout | 变化帧UI中位数／最大值 |
| --- | ---: | ---: | ---: |
| 图块首次目录加载后的冷滚动（此段为Folder资源属性） | 42 | 0 | 4.306／8.775ms |
| 列表滚轮6次 | 12 | 0 | 5.487／7.349ms |
| 列表拖动条4次 | 38 | 0 | 4.405／7.329ms |
| 图块拖动条4次 | 38 | 0 | 5.256／7.043ms |
| 图块滚轮6次 | 12 | 0 | 5.447／6.548ms |
| 材质属性滚轮6次 | 18 | 0 | 1.399／4.223ms |
| 材质属性拖动条2次 | 6 | 0 | 1.679／1.935ms |

以上片段均无Occluded／失焦事件。UI与材质稳定空闲分别45.460秒、45.401秒，
各0更新／0上传／0present。中文Draft滚动后保持同一焦点，Escape恢复“按钮”，
前后完整作品查询JSON相同（P7/D1、dirty=false）。
新包再连续切换M06、M05、Housing.001，实际完整材质球正常显示，最终4贴图作者来源；
材质查询P7/D0、dirty=false，无Retry。
[全部片段、原始文件哈希、截图和限制](cold-preview-native-acceptance.json)。

旧包Native曾有冷完成10次Layout、中间包拖动160帧中1次未标明owner的Layout；
本次新包上述滚动片段均为0。独立真实回归证明通用通知的机制问题，但旧Native单帧
缺少owner追踪，不能宣称已逐帧证明同一原因；额外旧热拖动样本原本也是0并已保留。
不把不同运行阶段的耗时宣称为严格成对加速比例。ui_ms是Host CPU更新耗时，
不是GPU耗时／输入到显示延迟或恒定FPS保证。

本轮已确认的修复按阶段提交，Native目标场景通过；先前锁屏、TCC和部分门禁段落
保留历史状态，不覆盖当前结论。最终共享wasm、fmt、文档与diff检查通过。
保留AX全树成本、有界图标冷重建权衡、合法图集追赶与原作者权威；
没有因此声称完整安全审计、全workspace/all-targets或实际Web浏览器验收。
