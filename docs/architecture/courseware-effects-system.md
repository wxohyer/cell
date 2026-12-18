# 课件特效系统：精简架构提案

> 格式代际说明（2026-10-04）：本文保留当时设计与数字；其中旧格式兼容、epoch 屏障和迁移方案已被[当前格式基线](format-baseline.md)取代，不是当前可调用 API。

日期：2026-09-13。状态：**2026-09-13 方案已批准并实施；本轮验证完成，待用户最终验收。实际接口/性能/差异见[施工记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/courseware-effects-implementation.md)。**

上游：[产品设计](../product/courseware-effects-prd.md)。配套：[文件规格](courseware-effect-format-v1.md)、
[评审与阶段](../product/courseware-effects-review.md)。本提案收拢旧[特效总体设计](three-d-effects-system.md)的首版范围，
沿用已采纳的 [ADR-0027](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0027-three-d-domain-and-effects.md) 模块边界，不另建特效平台。

## 1. 设计结论

采用 **声明式 Effect 资产 + 按时间直接求值的 CPU 内核 + GPU 实例绘制**。
只有两种输出：贴图粒子、带 UV 动画的代理表面。粒子运动只有路径跟随和简单弹道。
资源可组合多个发射器与表面层，但没有节点图、脚本、子发射器或可插拔求解器框架。

这组能力直接满足内燃机课件，也使前后逐帧与随机定位可在有限时间内完成。
GPU 模拟、体积和碰撞需要历史状态及更复杂的同步，不应为第一版增加检查点系统。
后续确需这些能力时用新的语义版本/能力 profile 接入，不能偷偷改变 v1 的求值结果。

## 2. 实施前事实与缺口

源码核对基线：`main` / `4ab7a3d`。下表是设计输入，不是本次实现清单的完成声明。

| 当前入口 | 已有能力 | 本期需补 |
| --- | --- | --- |
| [AssetDocument](../../three_d/src/asset/mod.rs) | Model/Material/Texture/Animation、稳定 LocalId/AssetRef | Effect 数据分支、独立 schema 和严格验证 |
| [ProjectDomainAdapter](../../project/src/domain.rs) | 候选导入、引用关系、Action/Diff、复制、迁移 | 注册 Effect Adapter，接齐同一生命周期 |
| [曲线数学](../../math/src/geometry/curve/mod.rs) | Bezier 等曲线 | 有界三次曲线、弧长表；避免每粒子分配高阶曲线临时数组 |
| [动画采样](../../three_d/src/animation.rs) | 按时间求姿态、基础 PlaybackSession | 机械和特效的共享播放组、绝对时间与原子 Seek |
| [场景预览](../../frontend/scene_view/src/scene_preview.rs) | 文档自身动画时钟 | 明确目标实例，不能把同 Model 的所有实例当一台发动机 |
| [HDR overlay](../../render/src/three_d/view.rs) | 显示变换前线性颜色、只读深度 | 粒子实例绘制、UV 代理层；不需要通用 RenderGraph |
| [Scene 组件](../../three_d/src/document/scene.rs) | 场景/Prefab 与现有模型动画组件 | 类型化 EffectComponent、稳定锚点和时钟引用 |

当前文档动画时钟、UI 的 `animation` crate 和未来课程时钟职责不同。不能把 UI tween 的完成回调
当粒子出生，也不能让各个视口自行 `update(dt)`。完整 Blueprint 外部运行桥仍是另一个范围。

## 3. 模块所有权

| 所有者 | 拟增加的职责 | 不持有 |
| --- | --- | --- |
| `cell_3d::effects` | EffectAsset、类型验证、编译后的只读 EffectProgram、解析求值、Draw 数据 | 文件 IO、项目会话、Widget、GPU |
| `cell_3d::runtime` 的窄时间模块 | PlaybackGroup/TimeSample 的平台无关合同与控制 | 墙钟读取、平台事件、独立作者历史 |
| `cell_3d_tools::effects` | 候选/交换描述转换、atlas 元数据规范化、结构化诊断 | 源工具运行环境、网络服务、GPU、项目发布 |
| `scene_editor` | Effect Adapter、Scene/Prefab 绑定 Action、引用/Diff、身份重映射、快照读取 | 渲染及逐帧作者修改 |
| `render::effects` | 冻结帧上传、billboard、固定 UV shader、透明排序、缓存释放 | 课件时间推进、粒子模拟权威、项目路径 |
| `app/cell_editor` | 预览页签、设备无关播放意图、最小绑定界面、宿主时钟与任务组合 | 另一套格式、存储、Undo 或资源事实 |

`EffectProgram` 由核心编译器统一产生，工具层调用它做预检，不实现第二个求值器。
无需新增 crate 或第三方模拟库。新增依赖边若在实施中确有必要，须更新依赖理由和检查器。

```mermaid
flowchart TD
    I[GUI / Agent / CLI 意图] --> C[Project Command + Domain Adapter]
    C --> A[Effect / Scene 作者文档与依赖]
    A --> S[授权且固定版本的只读快照]
    S --> P[EffectProgram / Animation 数据]
    H[宿主持有 PlaybackGroup] --> T[单一 TimeSample]
    T --> M[机械姿态 + 锚点变换]
    T --> E[Effect 解析求值]
    P --> M
    P --> E
    M --> E
    E --> F[完整 FrameSnapshot]
    M --> F
    F --> R[render 实例绘制]
```

## 4. 资源、作者状态与派生状态

| 对象 | 生命周期/权威 |
| --- | --- |
| `EngineCycle.fx` | 项目目录中的逻辑文件；Catalog 为 `Custom("cell.effect")`，Project 保存 Revision |
| Texture / 静态 Model 依赖 | 复用现有资产；Effect 不内嵌重复图片或创建私有材质数据库 |
| EffectComponent | Scene/Prefab 作者文档，保存效果引用、锚点、动画映射及有限实例覆盖 |
| EffectProgram | 由已验证版本编译的只读缓存，含路径弧长表/曲线/出生时间安排 |
| PlaybackGroup / FrameSnapshot | 可重建运行状态；保存时间、请求代次、姿态和粒子绘制结果，不进入 Undo |
| GPU buffer / 排序 / 相机 | 可丢弃派生缓存及视图偏好，不构成资产修订 |

保存后的依赖使用既有 `AssetRef { asset, revision }`。未固定的引用仅在一次已授权 Catalog 快照内
解析为精确版本，整次播放冻结该结果；加载完成还须核对项目/会话/请求代次。精确版本失效不回退为 current。
编译缓存键包含 Effect 内容版本、依赖精确版本、语义 profile；每实例时间、姿态、覆盖放在实例层，不能污染共享缓存。

效果文件内部只有局部锚点，不保存用户工程里的实体路径，因此可跨项目复用。
引用的 Texture/Model 经导出依赖包和重导入身份映射迁移；不承诺仅复制 JSON 就同时拥有图片。
首版 Effect 不引用 Effect，资源图无递归求值。

## 5. 时间、循环与直接定位

### 5.1 一个播放组，多个消费者

组时钟使用 120 ticks/s；8 秒周期为 960 ticks。逻辑时间与显示插值分离：
`TimeSample = { absolute_tick, fraction, cycle_index, phase_tick, request_generation }`。
`fraction` 在 `[0,1)`；所有消费者使用同一个采样时间。60fps 的帧栅格间隔为 2 ticks，界面明确显示采样帧率。
暂停保留当前完整采样（包括 fraction），不暗中跳到附近一帧。前/后一帧分别定位严格更早/更晚的帧栅格：
以秒计为 `(ceil(t*60)-1)/60` 与 `(floor(t*60)+1)/60`，再按可显示范围钳制；已在栅格上就是 ±2 ticks。
连续播放可以插值，不把机械锁成 120 个离散姿态；预览帧率首版固定 60，后续若开放必须能整除 tick_rate。

宿主每次更新只从有效经过时间生成一次目标时间，不由 GPU encode、相机操作或多视口数量推进。
系统挂起/文档隐藏按既有预览策略暂停并重设墙钟锚点；正常卡顿后直接求新的目标时间。
不得把当前 Scene `dt <= 0.25s` 的截断直接继承为课程时间规则，导致机械和效果各自丢时间。
独立预览与 Scene 各有自己的播放组；同一 Scene 中的机械和特效共组。未来课程播放器可复用该合同。

### 5.2 无逐帧积分的粒子

给定 `program + seed + bindings + target_time`，枚举目标时间前有限寿命窗口内的出生记录。
出生键由发射器 LocalId、出生类型与序号确定；视觉随机值由版本固定的随机算法决定，不受帧率、遍历顺序或可见性影响。

- 弹道：`position(age) = origin + velocity * age + 0.5 * acceleration * age²`。
- 路径：`u = age / lifetime`，沿预编译弧长表定位，在路径法截面加入固定随机偏移。
- 颜色、尺寸、表面透明度、UV、flipbook 都由同一个目标时刻/年龄直接求值。
- CPU 数据在同语义版本、相同输入下可重复；Native/Web 以浮点容差和视觉误差验收，不承诺 GPU 位级一致。

这里只显示解析的视觉 burst，不发出音频、Blueprint 或计分事件，也不触发子发射器。
因此向后 Seek、重复编码和跨循环不会重复执行外部副作用。将来加入业务事件需单独定义交付/去重合同。

### 5.3 有限播放与周期播放

资源声明 `once` 或 `periodic`，两者不是隐含的历史积累：

- `once`：开始前没有粒子，发射停止后保留寿命内的尾迹。文件时长必须覆盖最后出生和最大寿命；结束为空。
- `periodic`：定义稳定循环。寿命不超过周期，求值包含本周期和上个周期仍存活的粒子；第 0 帧也包含虚拟上周期的尾迹。
  随机样式每周期重复，出生实例身份仍含循环号。相同相位及相同锚点姿态得到相同视觉状态。
  这是首版避免尾烟在边界突然清空的明确选择，预览显示“周期预热”。

界面关闭 `periodic` 的循环时，展示一个包含预热尾迹的周期并停在最后可显示帧；重新打开不改变资源语义。
界面对 `once` 开启循环时，每次重新播放有限效果，边界清空；文件本身须留足淡出时间。
停止回规范第 0 帧；周期模式回到周期预热画面，不承诺第 0 帧必为空。

### 5.4 Seek 与动画相位映射

`Seek` 更新 requested time；机械 Pose、锚点、粒子、UV 全部就绪后一次发布 committed FrameSnapshot。
旧请求晚到只回收结果，不能覆盖新画面。失败保留上一完整帧并显示原因，不拼接新活塞和旧燃烧。
向后单步就是定位较早时间，不给现有 `PlaybackSession::step` 传负数。有限播放到边界钳制。

绑定保存明确 Animation AssetRef 和对应的效果相位区间。映射形式：
`effect_phase = phase_start + clip_time / verified_clip_duration * (phase_end - phase_start)`。
绑定要求 Clip 时长为有限正数；零时长 Clip 只允许静态预览，不能作为机械时间源或创建相位映射。
`Cycle_720` 可映射 `[0,960]`，四个短片段分别映射 `[0,240]` 等区间；名字只是标签。
组保存不取模的时间和迭代身份，Clip 与 Effect 各自获得同一时间映射下的局部相位。
分段片段 Seek 仍求完整周期视觉（例如压缩起点的进气尾迹）；不要求先播放 Intake 才能看 Compression。
机械 Clip 端点和 Effect 的 960→0 边界必须在真实模型上联合验证，不能仅用计时器测试代替。

种子、资源/绑定/动画版本或时长映射变更会冻结新输入版本并原子重建当前目标帧；不得混用旧粒子缓存。
颜色/强度作为无历史的显示覆盖参与每次采样；首版不开放运行中修改发射率/路径的事件轨道。

### 5.5 播放区间、末帧与短片段边界

预览可显示帧以当前播放区间起点为栅格原点。时长 D>0 秒、F=60 时，帧号为
`0..ceil(D*F)-1`，最后帧时间 `t_last=(ceil(D*F)-1)/F`，始终小于 D。
拖到右边界、Seek(D) 或单步越界都定位 t_last，不把区间闭端点当作额外一帧。
非循环连续播放对所有消费者统一使用 `min(elapsed,t_last)`，最后一小段保持末帧，到 D 时暂停；
这样不会先显示下一阶段，也不会在停止时向后跳。很短的区间可以仅有第 0 帧。
此规则适用于预览运输控制，不限制内核直接求值：纯内核 `once(D)` 为空、`periodic(D)` 与相位 0 等价。

循环播放采样半开区间 `[0,D)`，跨 D 时机械与 Effect 一起折返；不能只有 Effect 取模。
下表的相位为 Effect ticks，f∈(0,1)，无实例偏移：

| 情况 | 规范结果 |
| --- | --- |
| 整周期相位 0 | Intake 开始，可能存在前周期排气尾迹 |
| 整周期相位 239+f | 仍未进入 Compression；同一时刻采机械姿态 |
| 整周期精确相位 240 | Intake 停止出生，Compression 开始，仍可有进气尾迹 |
| Intake 短片段结束/Seek 到其 D | 末显示帧映射相位 238（本例 2s/60fps），不进入 240 的 Compression |
| 整周期相位 959+f | 排气阶段及其尾迹 |
| 整周期循环跨 960 | 机械 Clip 与效果一起折返到 0；循环号递增 |
| 整周期关闭循环后结束 | 末显示帧映射 958，保留该完整帧 |

短片段的循环只重复其显式相位段（如 Intake 的 0..240），界面称“重复当前阶段”；
它不保证阶段首尾连续，也不意味着自动进入下一阶段。周期尾迹连续的承诺只适用于完整周期与可重复锚点姿态。
绑定完整循环前比较机械首末姿态；源 Clip 不连续时给出可定位告警，要求作者调整来源/映射后再验收连续性，
不自动补关键帧或混合来掩盖来源差异。

## 6. 空间绑定与 UV 层

首版粒子只支持 **锚点局部空间**。路径及粒子随该锚点当前变换整体运动。
发动机进排气应绑静止的发动机/管道根，火花绑火花塞；不能把排气尾烟绑到往复活塞。
把尾烟释放到世界空间需要采样出生时的发射器姿态，尤其自由拖动有历史依赖；本期明确不做。
本期也没有碰撞，路径和管径必须由作者布置在可见通道内，不能承诺自动避开管壁。

锚点候选来自授权查询。作者绑定有两种明确形态：Scene 中保存完整目标身份；Prefab Definition 内保存
`prefab_local` 的相对实体/组件 ID，加可选 Model AssetRef/Node LocalId。首版 Prefab 相对绑定只指向该定义直接拥有的
实体/组件，不能跨到外部 Scene 或嵌套 Prefab 内部；时钟引用遵守相同限制。
实例化时由快照将相对引用补全为 Project、Scene、Entity/Prefab 实例路径、Model 组件、模型精确版本和 Node LocalId；
实体锚点省略模型部分。因而同一 Prefab 放置两次会得到不同运行身份，无须改写 Prefab 资产。
Binding 加局部 TRS 偏移；名称与数组下标均不得作为身份。模型重导入、节点删除或实例改变后重新验证，失败停用相应实例并提示重绑。

代理表面是 Effect 拥有的一层几何：内置 quad / 开口圆柱壳，或已导入静态 Model 中指定 node/primitive。
仅读取 UV0，使用固定 unlit shader 的颜色、透明度、UV 滚动/旋转与序列帧。
可按效果相位调整表面缩放/颜色/透明度，表达压缩与燃烧扩张。没有合适 UV 的缸体使用代理壳；
本期不在原模型任意 PBR 材质槽上注入 shader，也不每帧修改共享 MaterialAsset。
模型动画本身保持现有 PBR 渲染，代理层和机械在同帧按绑定变换组合。

## 7. 渲染与性能边界

CPU 输出稳定粒子 ID、位置、尺寸、面向、线性颜色与 atlas 帧；Renderer 上传有界实例数组。
Billboard 面向当前相机，但其出生/运动不依赖相机。固定 shader 支持 `alpha` 和 `additive`，
颜色在线性 HDR 中合成，最后沿宿主统一显示变换输出。纹理按声明读取，straight alpha 在 shader 转为一致的预乘表达。

首版接 `encode_with_linear_overlay`，深度测试开启、深度写入关闭。粒子和代理层汇总为一个透明列表，
按相机深度从远到近稳定排序，深度相同时使用实例/层/粒子 ID 排序。Mesh 层用中心深度近似，交叉平面排序不保证逐像素正确。
批处理不能破坏该顺序；纹理分组只合并相邻兼容记录。原生与 Web 共用 CPU 语义和实例化绘制。

**遮挡保证只覆盖不透明/alpha-mask 机械表面。** 当前 overlay 在透明 Mesh 后执行，
不能保证烟雾与透明缸体、Gaussian 之间的全局交叉排序；首个验收使用剖切的不透明发动机。
不透明场景深度可遮住粒子，但未承诺软粒子深度淡化、真实体积光照、折射或烟雾投影。
现有 overlay 的只读深度附件也不等于已经有可采样深度纹理；不在本期暗加深度合成管线。

拟议默认 profile（须在实施阶段实测调整，调整必须显式版本化）：

| 限额 | 单 Effect | 单 Scene / 加载阶段 |
| --- | --- | --- |
| 描述与依赖 | JSON ≤1MiB，32 个直接依赖；只允许 Texture/Model | 引用验证总预算沿 Project，并加 Effect 聚合限制 |
| 结构 | 8 emitter、4 surface、8 anchor、8 path，总 256 控制点 | 同时活动实例 ≤8 |
| 粒子求值 | 最坏寿命窗口的候选出生数 ≤4,096；不靠死亡随机过滤绕过 | 候选总数 ≤16,384；实际存活数不超过它 |
| 路径与曲线 | 每 path ≤16 段；固定 64 分段/Bezier；每属性曲线 ≤16 点 | 编译一次，帧内无逐粒子堆分配 |
| 时间 | 120Hz，周期 ≤60s；单寿命 ≤30s 且不超过周期 | 不执行历史帧追赶 |
| 图片 | ≤2,048²；RGBA8 + mip 估算驻留 ≤64MiB | 去重后 ≤128MiB；加载 CPU 解码峰值另限 256MiB |
| 代理几何 | 合计 ≤20,000 三角形、GPU 几何 ≤8MiB | 按实际不同资源和实例上传分别记账 |
| 代理 Model 输入 | 描述及引用计入总预算；源块读取合计 ≤32MiB，CPU 解码 ≤64MiB | 只读被使用 primitive 的位置/UV/索引；若复用全图加载，则全图计账并在读取前拒绝超额 |
| 每帧粒子实例上传 | 每记录目标 ≤96B，≤384KiB | ≤1.5MiB，布局实施后核实 |

粒子预算按最大寿命计算，包括周期重叠与 bursts；加载前验证，Scene 拒绝会超总预算的新实例，保留已有实例。
GPU 分配前按去重引用统计 mip、缓冲及在途上传；失败可回退到上一完整快照，不能强行分配再“观察”。
整屏透明过绘受相机影响，静态文件预算无法保证 GPU 时间：视锥外剔除，记录可见 quad 覆盖像素估计及 GPU 耗时；
默认以 1080p 累计 8 屏面积作为过绘诊断阈值，超出给出资源/层定位，不偷偷减粒子或缩小画面。
若真实样本达不到 PRD 的 2ms 增量目标，先调整样本密度/尺寸并记录 profile，不增加未经评审的 GPU 求解架构。

## 8. 项目接入、身份与迁移

### 8.1 同一写入入口

候选来自文本/LLM/通用导入包，依次经过尺寸与语法、结构、依赖类型/身份、运行预算校验。
预览是暂存只读候选；保存/替换经 Effect Domain Action 或候选资源图导入，由 ProjectCommand 一次提交。
贴图与 Effect 一起导入时同事务发布，缺一项全部不发布；不走一个能绕过 Domain 校验的裸 `ImportFiles` 路径。
作者已确认但未保存的结果仍归 ProjectSession；连续 UI 临时覆盖不写历史，确认才一次 Command。
所有界面输入先经统一 Input 逻辑边界形成 Play/Pause/Seek/Step/Orbit 等设备无关意图，再交运行/视图端口；
播放和拖动时间条只改运行视图状态，只读项目同样可用。Effect 保存、锚点/参数确认则经作者 Command，
不能把平台事件、按键状态或预览 Widget 的值当作运行时事实来源。

Adapter 必须覆盖创建/替换、引用发现、关系校验、复制重映射、语义正反 Diff、权限/预期 Revision、
保存重开和依赖删除保护。跨项目导入分配新 AssetId；复制 Scene/Prefab 时完整重映射内部锚点和时钟，外部依赖保持原义。
Prefab 定义复制按同一实体/组件映射更新 prefab_local 引用；仅实例化则保留定义内 ID，由实例路径区分运行身份。
Scene 中复制包含多个实例的子树时，锚点路径也走同一重映射；粘贴不能把内部时钟留指向原发动机。
复制 Effect 资源保留其局部 ID，换新的资产身份；不同资产内部局部 ID 相同不冲突。
未知写结果按既有会话恢复协议处理，不盲目重试；项目切换/取消后仍消费迟到 Applied。

### 8.2 采用类型化组件，显式迁移

建议新增窄的 `EffectComponent`，不把 JSON 字符串藏入 Custom。后者若没有领域解码会绕过
资产引用、语义 Diff 和身份验证；节省一个 enum 分支不值得形成第二套解释器。

| 现有文档 | 迁移后 | 保留不变量 |
| --- | --- | --- |
| 不含 Effect 的 Scene/Prefab | 原实体/组件内容不变，采用新可识别 schema | Entity/Component/Instance ID、Transform、动画和材质引用不变 |
| 新绑定 | 添加 EffectComponent、完整锚点与时钟映射 | 不改原模型/Animation 内容；精确资源身份可验证 |
| 旧实现无法识别新组件 | 通过项目 epoch 屏障阻止误写 | 不忽略组件后保存造成数据丢失 |

Scene/Prefab schema 与最低项目 epoch 必须作为同一小型迁移发布；具体号码在实施前按当时注册表分配，本文不预占。
先准备迁移计划与可恢复副本，通过正式 `MigrateDomains` 应用；失败保留原项目、已确认草稿与历史约束。
只读旧工程不自动升级；首次 Scene 接入验收在用户项目副本完成。独立 Effect 资产阶段也需登记最低可识别 epoch，
不能假设使用 `Custom` 就天然获得旧版编辑器的安全写入能力。

Scene 动画投影还需由“首个模型/同模型全部实例”收敛为完整实例目标。此项与 Effect 绑定一起验收，
是双发动机互不干扰的必要工作；不扩大成通用课程时间线编辑器。

## 9. 扩展与第三方边界

首期只接通用图片 atlas、已有 glTF/GLB 几何与受支持动画载体、Cell 规范的路径/UV 参数。
三种源工具的烘焙流程和损失在[交换规格](courseware-effect-format-v1.md#外部资源交换)登记。
没有 UE/Unity/Blender 工程解析器；不加载源 shader、脚本、Data Interface 或求解器。

扩展点保持具体：将来增加输出/运动枚举时提升语义版本；专用源工具转换器只产同一候选格式；
未来粒子编辑器也通过同一 Action 和规格工作。Blueprint 仅通过设备无关运行控制端口消费实例句柄，
句柄绑定 run/instance/generation；本期不实现这套桥，不让它成为预览与 Scene 交付的前置。
VDB/流体等需要独立资产、预算和 renderer 能力评审，不把空 backend trait 当作已完成可扩展性。

## 10. 验收顺序与风险

[四项架构决策](../product/courseware-effects-review.md)已获用户批准，按阶段实施；最终以独立特效和 Scene 的 .cell 项目播放验收。
每阶段分别提供格式/CPU测试、Native/Web 编译、运行与视觉证据，不能用编译通过代替真实课件检查。

- 纯内核：播放与 Seek 一致、前后 N 帧、burst 边界、周期预热/尾迹、曲线退化和预算拒绝。
- 项目：GUI/无窗口 Command 等价、暂存不改权威、确认一次事务、取消/冲突、Undo/重开、复制和旧工程迁移。
- 渲染：黑/白背景透明边缘、atlas 边界、遮挡和排序；CPU/GPU与读取/解码/上传各自计时。
- 真实场景：用现有 8 秒实际 Clip 核对进气→压缩、点火和循环；双实例不同相位，暂停和多视口不改变时间。
- 交换：固定三款软件/导出器版本，各一个实际烘焙样本；公开近似/拒绝项。官方文档调研不等于导出验收。

主要风险是路径摆放和透明贴图的美术质量、当前动画实例绑定改造、项目迁移，以及移动/透明模型下的空间与排序限制。
如果用户需要世界空间尾烟、透明玻璃内正确体积层次或任意外部图直接导入，应重新评审范围，不能在本期验收时补造这些承诺。
