# Effect v1 文件与交换规格草案

日期：2026-09-13。状态：**v1 已实现；机器可读约束见 [JSON Schema](../../three_d/docs/effect-format-v1.schema.json)，运行边界与验证见[施工记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/courseware-effects-implementation.md)。**

本文是后续类型定义、JSON Schema、Agent 操作说明和兼容测试的共同设计输入。
语法、求值与限制必须同时实现才可宣布支持；不能仅据此后缀接受未验证 JSON。
上游：[产品](../product/courseware-effects-prd.md)、[架构](courseware-effects-system.md)。

## 1. 文件与候选协议

- 扩展名建议 `.fx`；Catalog kind 为 `Custom("cell.effect")`。
- 沿现有 AssetDocument 信封：`schema_id = "cell.effect"`、`schema_version = 1`、`data.kind = "effect"`。
  `data.value` 为下面的 Effect 定义。此新增分支沿正式资产信封，不另建平行格式。
- 编码 UTF-8 JSON，不允许注释、NaN/Infinity、重复对象键、未知字段、未知枚举或额外隐式模块。
- 所有 ID 是资产内部稳定 `LocalId`，沿既有最多 128 字符限制。编辑保留原 ID；删除后的语义对象不复用其 ID。
  各类 ID 在其命名空间内唯一，引用必须指定字段语义；空字符串、数组下标和显示名不能替代身份。
- 结构上限详见架构预算；所有递归解析有深度上限 32，数值与枚举先验证再构建大数组。

`resources[].source` 支持三种互斥形态。

| 形态 | 允许位置 | 语义 |
| --- | --- | --- |
| `{ "alias": "fx.smoke" }` | LLM/外部来源候选、暂存预览 | 别名必须存在于 Host 提供的有限清单；不作文件路径解释 |
| `{ "asset": "<AssetId>", "revision": "<AssetRevisionId 或 null>" }` | 已提交的 Effect | 字段形状复用既有 AssetRef；实际 ID 由项目验证/分配 |
| `{ "builtin": "soft_circle" }` | 纹理槽 | 内置程序化粒子贴图，无外部依赖 |

第二行是形状说明，尖括号文本不是有效身份。Host 将候选别名解析为导入绑定槽，再由正式候选导入
协议重写为 AssetRef。提交后不留 alias 或外部 URL。`revision: null` 在每次快照内解析并冻结，
固定 revision 验证其资产归属且不回退。ImportRecord 留存来源清单和映射，不把绝对路径写进 Effect。

## 2. 定义字段

无“默认可扩展参数袋”。下面明确列出的字段之外一律报错；省略可选值只采用本节列明的默认值。
根信封与 `data` 字段必填；下表路径相对于 `data.value`。

| 字段 | 类型/约束 | 默认/用途 |
| --- | --- | --- |
| `name` | 非空文本，≤128 字符 | 必填，仅显示 |
| `profile` | 固定 `teaching_v1` | 必填，固定求值/随机算法与预算版本 |
| `tick_rate` | 固定整数 120 | 必填；存储 ticks，速度/UV 单位另用秒 |
| `duration_ticks` | 整数 `[1,7200]` | 必填；有限播放总长或周期长 |
| `play_mode` | `once` / `periodic` | 必填；不是从播放历史推导 |
| `seed` | u32 | 必填；Scene 可覆盖 |
| `wind` | 三轴世界空间风加速度，每分量在 [-25, 25] m/s² 内 | 可省略，默认为零。弹道粒子叠加 ½at² 位移，烟火接收同一全局风力，路径粒子沿指定轨迹运行 |
| `resources` | ≤32 项 `{id, kind, source}`；kind 为 `texture` / `model` | 必填，可空；所有引用须解析并类型匹配 |
| `anchors` | 1–8 项 `{id, preview_transform}` | 必填；独立预览布局，Scene 使用外部 Binding |
| `paths` | ≤8 项 `{id, segments}` | 必填，可空；每段 4 个三维控制点 |
| `systems` | ≤12 项有序系统，最多 4 个烟火模拟 | 必填，可空 |
| `surfaces` | ≤4 项，结构见后文 | 必填，可空 |
| `metadata` | 只允许下面列出的来源字段，合计 ≤8KiB | 可选，不参与求值 |

`metadata` 白名单：`description`、`source_tool`、`source_version`、`source_asset_label`、
`bake_view`、`license_note` 为有界文本；`baked` 为 bool。单文本 ≤2,048 字符。
来源、许可说明由作者提供；不能以 LLM 自填字段代替实际授权或兼容验证。

通用数据约定：

| 类型 | 规则 |
| --- | --- |
| Transform | `{translation:[x,y,z], rotation:[x,y,z,w], scale:[x,y,z]}`；字段全填。四元数必须单位化到验证容差，不悄悄当 Euler |
| 坐标 | 右手系、Y 向上、米；位置分量绝对值 ≤10,000；方向与加速度同坐标系；Billboard 面向由 renderer 决定 |
| 基础 scale | 各分量 `(0,100]`；负缩放与源工具坐标变换在正式导入时一次转换 |
| 区间 `[min,max]` | 有限数，min≤max；等值表示常数，随机算法稳定分配通道 |
| 属性曲线 | 2–16 个 `{u, value}`，u 严格递增，首尾为 0/1；分段线性，区间外钳制，无脚本表达式 |
| color 曲线 | value 为线性 RGBA，各通道 `[0,1]`；亮度由 intensity 单独乘，不将 RGB 当 sRGB 再次解码 |
| size / scale 曲线 | 粒子 size 为米 `[0,10]`；表面 scale 为三维非负倍率 `[0,100]`，可缩到 0 表达消隐 |

路径每条 1–16 段、所有路径合计 ≤256 控制点；相邻段端点必须重合到规定容差。
路径控制点、半径截面、弹道初速/加速度统一属于 emitter-local；最终粒子位置为
`anchor_world * emitter_transform * local_position`，不能忽略或重复应用 emitter Transform。
Billboard 的 size 表示正方形边长；世界边长乘该组合矩阵线性部分三个列向量长度的最大值。
非均匀缩放会改变路径截面，而 billboard 保持面向相机的正方形；不承诺任意缩放下保持物理等速。
每段固定 64 个弧长近似区间，累计长度正且有限。全部重合、断裂和无法建立切线的退化段拒绝。
路径插值在段内用三次 Bezier；反查长度只用有界表和固定插值，不随帧率重新细分。
曲线半径截面使用平行传输基，禁止因 Frenet 法向翻转导致粒子抖动；算法版本属于 profile。

## 3. 特效系统和粒子发射器

`systems[]` 的每一项包含稳定的 `id`、显示名 `name`、开关 `enabled` 和带类型的 `kind`。
`kind` 只接受以下两种 `type` 和对应的 `definition`。旧版顶层 `emitters` 或 `fire` 会被拒绝，没有迁移分支。
禁用系统保留作者参数、身份和预算占用，跳过输出。隐藏、独显和预览调试属于视图状态。

| `kind.type` | `kind.definition` | 身份和预算 |
| --- | --- | --- |
| `particle_system` | `emitters` 数组，元素见下表 | 全部系统合计最多 8 个粒子发射器，ID 在整个特效中唯一，供蓝图引用 |
| `fire_simulation` | `anchor`、`grid`、`flame`、`smoke`、`motion`、`fuel`、`lighting`、`rendering`、`objects` | 每个系统最多 32 个对象和 262,144 个体素，对象 ID 在所属系统内唯一 |

[烟火样本](../../three_d/src/effects/fixtures/campfire.fx) 展示完整结构。烟火对象支持发射器、力场和碰撞体。
力场可采用风、湍流、涡旋或径向力。省略 `targets` 表示作用于该模拟中的全局场，空数组表示没有目标。
指定目标时只能引用同一系统的持续发射器。烟火对象旋转采用 XYZ 欧拉角，单位为度。
烟火的 `anchor` 必须引用同一 Effect 中的锚点 ID。对象位置、旋转和力场以该锚点为局部坐标系。
资源预览使用预览变换，Scene 和 Prefab 使用对应 EffectComponent 的实体或模型节点变换与偏移。
世界风加速度先转换到局部空间，极小缩放下按求解器的 50 m/s² 上限截断。
见[混合样本](../../examples/particles/07_campfire_sparks.fx)和[场景运行合同](../../player/docs/scene-runtime.md)。

### 粒子发射器

| 字段 | 规格 |
| --- | --- |
| `id`, `anchor` | 稳定发射器 ID、已存在的 anchor ID |
| `transform` | 相对 anchor 的完整 Transform；必填 |
| `space` | v1 唯一值 `anchor_local`，必填；整个粒子随当前锚点变换 |
| `window` | `[start_tick,end_tick]`，整数，`0≤start<end≤duration`；发射半开区间 `[start,end)` |
| `rate_per_second` | 整数 `[0,4096]`，必填；与 bursts 可并用，二者不可同时无出生 |
| `bursts` | ≤16 项 `{tick,count}`；tick 严格递增且在 window 内，count 为 `[1,4096]` |
| `lifetime_ticks` | 两个整数 `[min,max]`，`1≤min≤max≤min(3600,duration)`；每粒子在闭区间内稳定均匀取整数 |
| `motion` | 下述 `path` 或 `ballistic` 带标签结构 |
| `output` | 共用贴图输出结构，见第 5 节 |
| `size_over_life` | size 曲线，u 为年龄/该粒子寿命 |
| `color_over_life` | color 曲线，同一归一化年龄 |

`motion` 只接受：

- 路径：`{kind:"path", path:<ID>, radius:<米>}`。radius `[0,1]`；粒子一生沿整条路径匀弧长运动。
  随机圆盘偏移在出生时按面积均匀确定（径向 radius*sqrt(U)）、沿路径平行传输；没有流体压力、扩散、碰撞或自动避障。
- 弹道：`{kind:"ballistic", speed:[min,max], cone_degrees:<角度>, acceleration:[x,y,z]}`。
  初始点为 emitter Transform 原点，沿局部 +Z 的均匀立体角锥面内取方向；锥半角 `[0,180]`，速度 `[0,100]m/s`，
  加速度各分量绝对值 ≤100m/s²；speed 在区间内均匀取值。运动在局部空间解析求值后再套当前 anchor/emitter Transform。

恒定发射率 r>0 时出生时刻为 `window.start + k * 120 / r`（单位 ticks，k≥0），仅取窗口内记录。
出生可以是分数 tick；比较边界使用有界整数有理数计算，不累积浮点 `dt`。`rate=0` 只有 burst。
rate 与 burst 的序号空间独立，同 tick 同时出生属于作者的组合意图，不自动合并。

存活定义 `0≤age<lifetime`，出生时年龄为 0，死亡边界不再绘制。编译按最大寿命推导最坏候选出生数，
包括 rate、burst 和周期尾迹，必须满足总预算；随机出更短寿命不能为超预算输入免责。
`once` 必须满足每个最后出生时刻加最大寿命不超过总长，不能在终点裁断未结束的粒子。
`periodic` 从同周期及前一周期枚举，负一周期是规范预热；视觉随机值不含循环号而每周期重复，
粒子实例 ID 含循环号避免同时存活记录撞 ID。规范求值不需要保存粒子池快照。

随机 profile 在实施阶段必须固定算法、种子编码及测试向量：以 Effect seed、发射器 LocalId UTF-8、
出生类型/序号、属性通道作为输入，禁止使用平台默认 HashMap hasher 或依赖遍历次序的 RNG。
发布 v1 前必须补齐上述算法常量；本草案不是允许不同实现随意选择算法的互操作承诺。

## 4. UV / flipbook 表面层

| 字段 | 规格 |
| --- | --- |
| `id`, `anchor`, `transform` | 稳定 ID、存在的 anchor、局部完整 Transform |
| `window` | 整数 `[start,end]`，`0≤start<end≤duration`；只在半开窗口内显示 |
| `geometry` | 以下三种带标签结构之一 |
| `output` | 第 5 节共用输出；面向沿 Mesh，首版不提供任意 shader |
| `color_over_phase` | color 曲线，u=`(effect_phase-start)/(end-start)` |
| `scale_over_phase` | 三维倍率曲线，同一 u；乘在 Transform.scale 上 |

Geometry 枚举：

- `{kind:"quad", size:[width,height]}`：局部 XY 平面、法向 +Z、中心 pivot，尺寸 `(0,10]m`；
  从 +Z 看，UV(0,0) 在几何左上，U 向 +X、V 向 -Y。
- `{kind:"cylinder_shell", radius:r, height:h, segments:n, pivot:"center"|"top"|"bottom"}`：Y 轴、无上下盖，
  r/h `(0,10]m`，n 为整数 `[8,64]`；pivot 必填，top/bottom 分别把顶部/底部中心放在局部原点，缩放围绕该点；
  U 绕圆周一圈，V=0 在 +Y 顶部、V=1 在 -Y 底部。采用双面绘制，不因观察内壁消失。
- `{kind:"model_primitive", model:<resource ID>, node:<LocalId>, primitive:<LocalId>}`：资源必须为 Model，
  验证完整 node/primitive 归属；仅一个静态 primitive 且有 UV0，不读取其原材质；骨骼/morph 拒绝。
  primitive 顶点在该节点局部空间，放置由本层 Transform 与 anchor 决定，不重复套源模型节点层级。

代理壳近似气缸内部的颜色/流动，不把一层透明壳标成三维体积。
没有 `target_material` 字段；修改原模型共享材质不属于此规格。

## 5. 共用贴图输出

| 字段 | 类型/限制 | 默认 |
| --- | --- | --- |
| `texture` | 已存在的 texture resource ID | 必填 |
| `blend` | `alpha` / `additive` | 必填 |
| `intensity` | `[0,16]`，乘 RGB，不乘 alpha | 必填 |
| `uv` | 以下完整对象 | 可选，默认恒等变换 |
| `flipbook` | 以下对象 | 可选，省略则完整单图 |

UV 对象：`{scale:[sx,sy], offset:[u,v], rotation_degrees:θ, scroll_per_second:[du,dv],
rotation_speed_degrees:ω, address:"repeat"|"clamp"}`。所有字段全填；scale `(0,64]`，offset 绝对值≤64，
rotation 绝对值≤360，scroll 分量绝对值≤64/s，rotation_speed 绝对值≤3600°/s。
使用局部单元 UV：`q = R(θ+ωt) * ((uv-0.5)*scale) + 0.5 + offset + scroll*t`，
再 repeat/clamp 到当前帧单元内部，最后映射到 atlas 当前帧内容区；不能滚到邻帧。
粒子 t 为 age 秒，surface t 为该层 window 内经过秒数。UV 沿 glTF 的图片左上原点、U 向右、V 向下，
正 θ 在该二维坐标平面呈顺时针；直接读取模型 UV0，不翻转共享 Model/Texture。

Flipbook 对象：

| 字段 | 规则 |
| --- | --- |
| `columns`, `rows` | 正整数，各≤32；`width % columns == 0 && height % rows == 0`；单元尺寸去除 padding 后须为正 |
| `first_frame`, `frame_count` | 从 0 开始，count>0，first+count≤rows*columns≤1024 |
| `padding_pixels` | 整数 `[0,16]`，表示每单元每边实际已有的填充像素，不是让 runtime 生成 padding |
| `order` | v1 固定 `row_major_top_left`：图片左上首帧，先向右再向下；与 UV0 同原点，不额外翻转图片 |
| `sampling` | `{mode:"lifetime"}` 或 `{mode:"fps", fps:<正整数1..120>, wrap:"clamp"|"repeat"}` |

`lifetime` 按粒子寿命或表面窗口长度等分所有帧：局部帧 `min(floor(u*count),count-1)`；
`fps` 局部帧为 `floor(t*fps)`，再 clamp/repeat 到 `[0,count)`。两种模式最终均为
`atlas_frame = first_frame + local_frame`。首版用离散帧，不做两帧交叉混合。
静态单图无需 flipbook；输出没有自动创建 mip/padding 的隐含功能。

双线性采样限制在当前帧内容区首末 texel 中心。以宽方向为例，单元左边 x、宽 w、padding p、图集宽 W：
`u_min=(x+p+0.5)/W`，`u_max=(x+w-p-0.5)/W`，把本帧 0..1 映射到该区间；V 同理。
padding=0 时仍遵守半像素边界，不能采到邻格；padding 表示图片已有的边缘延展像素。

资源导入需核对：PNG 为 straight alpha，颜色纹理为 sRGB 编码，通过 sRGB texture format 在采样过滤前解码一次，
shader 不再重复解码。alpha 保持线性覆盖率。首版其他 alpha/HDR 编码须在来源端或既有转换入口显式规范化。
设纹理 T、曲线 C、实例 tint I、总亮度 L，则 `A=T.a*C.a*I.a`、`P=T.linear_rgb*C.rgb*I.rgb*L*A`。
alpha 模式 `out.rgb=P+dst.rgb*(1-A)`；additive 模式 `out.rgb=P+dst.rgb`，二者都遵守透明度消隐。
合成目标 alpha 沿宿主合同保留，不重复预乘、不让 additive 强度改变目标覆盖率。
图集透明边缘应向 padding 延展正确颜色；若 mip 生成会串帧，Effect 采样限定到安全 LOD（最小首版可禁用 atlas mip），
不可仅看正面大图就宣布通过。资源的 mip 驻留预算仍按实际分配计。

## 6. 内燃机候选示例

下面是**语法有效的示意候选 JSON**，必须完成资源别名绑定后才能导入。纹理别名需由项目查询提供，坐标只是米制示意，
必须在实际发动机上标定锚点/路径。该例用三种粒子和一个 UV 壳演示规格；最终视觉需正式素材与迭代，
不能把示例点位当作对用户 GLB 的真实匹配结果。

```json
{
  "schema_id": "cell.effect",
  "schema_version": 1,
  "data": {
    "kind": "effect",
    "value": {
      "name": "Engine Cycle Teaching",
      "profile": "teaching_v1",
      "tick_rate": 120,
      "duration_ticks": 960,
      "play_mode": "periodic",
      "seed": 42,
      "resources": [
        {"id": "smoke", "kind": "texture", "source": {"alias": "fx.smoke"}},
        {"id": "spark", "kind": "texture", "source": {"alias": "fx.spark"}},
        {"id": "flow", "kind": "texture", "source": {"alias": "fx.flow"}}
      ],
      "anchors": [
        {"id": "engine", "preview_transform": {"translation": [0,0,0], "rotation": [0,0,0,1], "scale": [1,1,1]}},
        {"id": "plug", "preview_transform": {"translation": [0,0.1,0], "rotation": [0,0,0,1], "scale": [1,1,1]}}
      ],
      "paths": [
        {"id": "inlet", "segments": [[[-0.12,0.12,0],[-0.07,0.12,0],[-0.02,0.1,0],[0,0.04,0]]]},
        {"id": "outlet", "segments": [[[0,0.08,0],[0.03,0.12,0],[0.07,0.12,0],[0.16,0.16,0]]]}
      ],
      "systems": [{
        "id": "particles", "name": "ParticleSystem", "enabled": true,
        "kind": {"type": "particle_system", "definition": {
          "emitters": [
            {
              "id": "intake", "anchor": "engine", "space": "anchor_local",
              "transform": {"translation": [0,0,0], "rotation": [0,0,0,1], "scale": [1,1,1]},
              "window": [0,240], "rate_per_second": 160, "bursts": [], "lifetime_ticks": [72,96],
              "motion": {"kind": "path", "path": "inlet", "radius": 0.006},
              "output": {"texture": "smoke", "blend": "alpha", "intensity": 1},
              "size_over_life": [{"u":0,"value":0.008},{"u":1,"value":0.014}],
              "color_over_life": [{"u":0,"value":[0.05,0.25,1,0]},{"u":0.15,"value":[0.05,0.25,1,0.45]},{"u":1,"value":[0.2,0.5,1,0]}]
            },
            {
              "id": "ignition", "anchor": "plug", "space": "anchor_local",
              "transform": {"translation": [0,0,0], "rotation": [0,0,0,1], "scale": [1,1,1]},
              "window": [480,481], "rate_per_second": 0, "bursts": [{"tick":480,"count":24}], "lifetime_ticks": [6,12],
              "motion": {"kind":"ballistic","speed":[0.1,0.3],"cone_degrees":180,"acceleration":[0,0,0]},
              "output": {"texture":"spark","blend":"additive","intensity":4},
              "size_over_life": [{"u":0,"value":0.004},{"u":1,"value":0}],
              "color_over_life": [{"u":0,"value":[1,0.8,0.3,1]},{"u":1,"value":[1,0.2,0.02,0]}]
            },
            {
              "id": "exhaust", "anchor": "engine", "space": "anchor_local",
              "transform": {"translation": [0,0,0], "rotation": [0,0,0,1], "scale": [1,1,1]},
              "window": [720,960], "rate_per_second": 120, "bursts": [], "lifetime_ticks": [96,120],
              "motion": {"kind":"path","path":"outlet","radius":0.007},
              "output": {"texture":"smoke","blend":"alpha","intensity":1},
              "size_over_life": [{"u":0,"value":0.008},{"u":1,"value":0.025}],
              "color_over_life": [{"u":0,"value":[1,0.08,0.02,0]},{"u":0.1,"value":[1,0.08,0.02,0.5]},{"u":0.65,"value":[0.3,0.3,0.3,0.3]},{"u":1,"value":[0.3,0.3,0.3,0]}]
            }
          ]
        }}
      }],
      "surfaces": [
        {
          "id":"cylinder-flow","anchor":"engine",
          "transform":{"translation":[0,0.08,0],"rotation":[0,0,0,1],"scale":[1,1,1]},
          "window":[240,720],
          "geometry":{"kind":"cylinder_shell","radius":0.03,"height":0.08,"segments":24,"pivot":"top"},
          "output":{
            "texture":"flow","blend":"additive","intensity":1.5,
            "uv":{"scale":[2,1],"offset":[0,0],"rotation_degrees":0,"scroll_per_second":[0,0.8],"rotation_speed_degrees":0,"address":"repeat"}
          },
          "color_over_phase":[{"u":0,"value":[0.05,0.3,1,0]},{"u":0.49,"value":[0.05,0.3,1,0.3]},{"u":0.5,"value":[1,0.15,0.02,0.8]},{"u":1,"value":[1,0.08,0.02,0]}],
          "scale_over_phase":[{"u":0,"value":[1,1,1]},{"u":0.5,"value":[1,0.2,1]},{"u":1,"value":[1,1,1]}]
        }
      ],
      "metadata":{"description":"Four-stroke teaching approximation; anchor and path calibration required.","baked":false}
    }
  }
}
```

示例壳体围绕顶部缩放，避免压缩时缸盖端也移动；仍需实际锚点/高度标定，不会自动推断活塞行程。
序列帧效果只需换贴图，并在 `output` 增加例如以下对象；假设图片为 1,024²、8×8 网格且每格确实有 2px padding：

```json
{
  "columns": 8, "rows": 8, "first_frame": 0, "frame_count": 64,
  "padding_pixels": 2, "order": "row_major_top_left",
  "sampling": {"mode": "fps", "fps": 24, "wrap": "clamp"}
}
```

## 7. Scene Binding 规格

Effect 文件与 Scene 实例分开。以下是字段合同，不是绕过现有 Scene 序列化的第二份文件格式。

| EffectComponent 字段 | 必要语义 |
| --- | --- |
| `effect` | Effect AssetRef，类型与 revision 归属验证 |
| `enabled` | bool；只影响该实例，编辑经 Command |
| `seed_override` | 可选 u32；省略使用资源 seed |
| `tint`, `intensity` | 线性 RGBA `[0,1]`、强度 `[0,16]`；默认白/1；相乘不修改资源 |
| `anchors` | Effect anchor ID → Scene 完整目标或 Prefab 相对实体/组件 ID + 局部偏移 Transform；必须全部满足，禁止名称猜测 |
| `clock` | 独立 Scene 播放组，或 Animator 作者目标引用（Scene 完整／Prefab 相对），按下文解析；须属于同一有效运行上下文 |
| `clip_phase_maps` | Animation AssetRef + 作者目标引用（同 clock 的身份规则）+ `phase_start_tick/phase_end_tick`；非空区间包含于 Effect 周期，禁止重复 Clip 映射 |
| `phase_offset_ticks` | 整数 `[-duration,duration]`，默认 0；在映射后加到 Effect 时间，不改变机械 Clip 本身 |

Animator 的候选 Clip、时长及 Model 目标由快照验证；时长必须为有限正数，零时长 Clip 仅作静态预览，不能建映射。
机械和特效的整体错相若需调整，应调整组映射；
`phase_offset_ticks` 是作者显式让该效果提前/延后的实例覆盖，不可被 UI 当作修补运行时间差的隐式补偿。
偏移后 `periodic` 使用欧几里得除法保留循环商，并取 `[0,duration)` 相位；`once` 不取模，
有符号时间小于 0 或大于等于 duration 时为空，避免负偏移从尾部开始或终点重新出生。
映射缺失时显示未绑定/禁用，不擅自选择第一个 Clip 或第一个 Model。没有机械动画的效果可绑定 Scene 自由播放组。
Prefab Definition 中的 anchor/clock 使用 `prefab_local` 身份形态，只指向该定义直接拥有的实体/组件，
可带已验证的 Model AssetRef/Node LocalId；不保存尚不存在的目标 Scene/实例路径，也不跨嵌套定义边界。
Scene 绑定使用完整目标；快照实例化后为两种形态都补齐完整运行身份。复制定义重映射内部实体/组件引用，
实例化保留定义内 ID 并由实例路径隔离，Scene 子树复制同步重映射实例路径，不能让副本仍驱动原件。
时间条、前后帧和 Clip 端点遵守[播放区间与末帧合同](courseware-effects-system.md#55-播放区间末帧与短片段边界)，
内部精确求值的 duration 边界不是 UI 有界 Clip 的额外末帧。
首版只接受可直接求目标时刻姿态的实体/模型节点锚点，不接受依赖未记录交互历史的世界尾迹。

## 8. 大模型生成合同与诊断

向大模型公开的是版本化规格、允许的资源别名/anchor 候选、用户效果说明及预算，而非真实 OS 输入事件。
第一版只需文档说明 + 程序可查询的 schema/validate/save 能力，不绑定任何 LLM 厂商、不在 Effect 中保存提示词。
操作名在实施时纳入现有领域发现端口；下面是语义职责，尚不是可调用 API 名称：

1. 查询规格/资源：返回已授权的 schema profile、允许依赖的类型/别名，以及真实锚点候选和所属身份。
2. 生成候选：只输出 JSON，无代码、URL、下载指令或自行编造 AssetId；不确定位置时返回需要标定的锚点说明。
3. 校验：依次检查解析、类型与字段、身份/依赖、预算、目标兼容性；返回结构化问题而不改项目。
4. 临时预览：在输入冻结下检查时间点 0/240/480/720/959 及循环边界、暂停/回退；未绑定时仅用 preview_transform。
5. 保存：使用用户授权范围内的 Project Command；检查预期 Revision 和最终回执。Scene 绑定是另一条明确作者命令。

临时预览仍用正式解析/求值/渲染链路，不做一个容错更多的“LLM 专用播放器”。
校验失败可由大模型修正同一个候选，不能通过关闭限制来求成功。

诊断记录最少为 `{code, severity, json_pointer, message, expected, actual}`；不把堆栈或路径泄漏当产品错误说明。
拟议分类：`UnknownField`、`UnsupportedProfile`、`InvalidRange`、`DuplicateLocalId`、`MissingReference`、
`WrongAssetKind`、`StaleBinding`、`DegeneratePath`、`InvalidAtlas`、`BudgetExceeded`、`UnsupportedSourceFeature`。
schema/依赖/预算错误阻止保存；美术近似与烘焙损失作为可见告知，不能替代结构校验。

## 外部资源交换

### 9.1 最小通用包

首版交换入口是“描述文件 + PNG/atlas + 可选 GLB”，不是 `.uasset` / Unity Prefab / `.blend` 执行环境。
可以是用户选择的目录；不要求开发新压缩包格式。Host 在授权来源根内把逻辑别名解析为规范化相对文件，
拒绝越界路径/不受支持的链接与 URL；runtime 只看到已验证字节和项目资源。
原始帧序列应先由源软件或离线工具打成规则 atlas；首版不额外建设帧序列装箱编辑器。

交换元数据至少记录图片尺寸、行列/首帧/帧数、采样率或 lifetime、播放顺序、padding、alpha、色彩空间、
单位、UV 原点、pivot、平面尺寸、烘焙视角/光照、是否循环、源软件/导出器版本。
其中可执行部分写入 Effect/Texture，来源部分进 ImportRecord/metadata；缺失的关键值不能靠猜测静默补全。

### 9.2 来源能力与实际限制

以下是 2026-09-13 官方资料调研所得的导出路径，**尚未实际运行三款软件完成交换验收**。

| 来源 | 建议流程 | 在 Cell 中的结果与损失 |
| --- | --- | --- |
| Unity ParticleSystem | 原贴图直接复用；简单 rate/burst/颜色/尺寸/UV 用有限规格重新描述 | `approximated` 行为；碰撞/噪声/子发射器等未映射需报告 |
| Unity 复杂效果 / VFX Graph | Recorder 选支持透明的 Camera/Render Texture 来源输出 PNG 序列，再打 atlas | `baked` 外观，视角/光照固定；不是 VFX Graph 执行 |
| UE Niagara | Niagara Baker 定时间窗/采样率/网格后烘焙；将 UE 纹理资产输出为外部图片，核对 alpha/HDR 转换 | `baked` 外观；Data Interface、模块和事件不随图片保留 |
| Blender | 原工具完成模拟，透明背景渲染 PNG 序列并打 atlas | `baked` 外观；不导入 Geometry Nodes 或流体求解 |
| 三者的 Mesh 载体 | 走现有 glTF/GLB 导入，并验证 Cell 已支持的节点/骨骼动画子集 | `accepted` 的几何/动画载体；粒子行为、任意 shader 不随之导入 |

模型动画通过 Scene 锚点带动效果；Effect 自带 `model_primitive` 仍只接受静态 primitive，二者不是同一种入口。

Unity Recorder 的 alpha 受来源/格式限制，Game View 不提供该选项，不能笼统承诺任意场景直接输出透明序列。
见 [Unity Recorder](https://docs.unity3d.com/Packages/com.unity.recorder@5.1/manual/RecorderImage.html)。
Texture Sheet Animation 使用网格图集，可作为有限参数映射的参照，见
[Unity Texture Sheet](https://docs.unity3d.com/6000.0/Documentation/Manual/PartSysTexSheetAnimModule.html)。

Niagara Baker 输出 tiled 纹理，图片宽/高应分别为列/行数的整数倍；烘焙生成的 UE 纹理资产仍需取得外部图片文件，
不是 Bake 后直接得到 Cell 资产。见 [Niagara Baker](https://dev.epicgames.com/documentation/unreal-engine/niagara-flipbook-baker-quick-start-guide-in-unreal-engine?lang=en-US)。

Blender 支持图像序列输出和透明 Film，见
[Rendering Animations](https://docs.blender.org/manual/nl/4.5/render/output/animation.html)、
[Film Transparent](https://docs.blender.org/manual/en/latest/render/eevee/render_settings/film.html)。
其 glTF 出口列出对象/骨骼/shape key 动画范围，但忽略物理、灯光和材质等其他属性动画；
Cell 当前仍明确拒绝 morph，不能把源工具支持等同于 Cell 已支持。见
[Blender glTF 手册](https://docs.blender.org/manual/id/5.0/addons/import_export/scene_gltf2.html)。

### 9.3 为什么不直接导原生图

Unity VFX Graph 资产含图、参数、编译 shader 和 operator bytecode；Niagara 模块/Data Interface 可依赖 UE 数据。
因此“它们不能作为本期通用描述直接执行”是依据官方运行模型作出的架构判断，不是断言未来无法编写转换器。
见 [VFX Graph Asset](https://docs.unity3d.com/Packages/com.unity.visualeffectgraph@17.0/manual/VisualEffectGraphAsset.html)、
[Niagara Overview](https://dev.epicgames.com/documentation/unreal-engine/overview-of-niagara-effects-for-unreal-engine)。

glTF 2.0 核心动画描述 translation/rotation/scale/weights，没有通用粒子发射/求解图。
扩展必须逐项评估，不能把这个核心边界写成“glTF 永远不能扩展”。见
[Khronos glTF 动画规格](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#animations)。

Alembic 中 Blender 粒子出口是动画点，而不是原粒子系统；OpenVDB 是体积网格，需要新的解码/序列驻留和体积渲染。
二者与 USD/VAT 一起后置，不借“兼容”名义引入新播放后端。见
[Blender Alembic](https://docs.blender.org/manual/nl/4.5/files/import_export/alembic.html)、
[Blender Volumes](https://docs.blender.org/manual/en/4.4/modeling/volumes/introduction.html)。

### 9.4 兼容报告与验证包

对输入描述/来源清单中声明的特性，输出逐项报告 `accepted / baked / approximated / rejected`，关联目标字段、损失和建议。
只收到烘焙图片时标记 `baked` 和“未审查源工程”；本期不读取源图，不能证明原工程所有模块均已被列出或保留。
不支持项默认拒绝整个候选；作者明确选择烘焙或移除后生成新的候选，避免未察觉的静默丢失。
首版不做三个专用插件，但实施验收必须固定软件版本，各准备一个合法 atlas 样本：

- 黑/白背景、近远距离和斜视检查透明边缘、padding/mip、帧序与坐标，只承诺烘焙视角附近的图像效果。
- 播放与随机定位同一帧，暂停/前后逐帧一致；PNG alpha、sRGB/linear 转换不造成黑边或亮度变化。
- 用三维路径粒子承担弯管进排气，不用一张固定视角的烟雾平面冒充任意视角的三维流动。
- 几何/模型动画单独验收，不把“GLB 导入成功”当作源效果完整迁移成功。

## 10. 从草案到可执行规格

用户审核后，首阶段将本规格变成严格类型/JSON Schema、固定 RNG 与路径算法测试向量、最小合法/非法资产夹具，
再通过同一 Domain 查询暴露给 GUI、CLI 和 Agent。所有默认值、数值容差、规范编码与错误码须有一致测试。
发布前锁定 v1；新增语义不能只增加未知字段并让旧播放器忽略。编辑器后续只写这套作者格式，不建立另一种特效正文。
