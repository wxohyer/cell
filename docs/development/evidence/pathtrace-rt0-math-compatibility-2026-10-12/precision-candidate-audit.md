# 独立补偿 lane／内部96字节累计候选审计

只读设计，没有修改源码或执行Cargo/GPU。纯IEEE分析写在precision-independent-arithmetic.json，不是生产实现通过。

## 原历史门的准确范围

原qualityclosure README明确：Material30v7／Material32完整Pixel80（sum/count/catcher/albedo/normal），4场景×两ABI、16²、**2SPP**、seed137，零ULP。此8对确是2SPP；它不是“全部历史输出都2SPP”。

现pathtrace_abi还要求16SPP两ABI同算法整图bit-equal，resize/continue8SPP等资格相等；这是candidate↔candidate，不要求新的累计与旧算法在所有高SPP相同。128SPP IOR捕获是旧diagnostic，代码不对某旧goldenSHA直接assert。

RT0原12重建是16SPP旧rendererSHA恢复；新renderer不能回写这些reference。V03a/b/c16SPP old/new五payloadexact与Web64SPP旧图exact曾作为“观测/生命周期无数学变化”的门通过，不能删除历史事实，也不能把它们外推成所有未来数学版本永久相同。若仍要求同一新默认算法对所有旧16/64/256结果zeroULP，普通精度修复可能与该要求冲突，必须保留失配并讨论契约，不偷偷把old/new换candidate/candidate。

## 96字节经典Kahan可行性与验证条件

像素前80字节字段布局保持，尾部新增vec4<f32> compensation，内部stride96；samearray storagebinding，Compact4仍4、Extended8仍8槽。Kahan每次合法贡献通用计算：y=value−comp；t=sum+y；comp=(t−sum)−y；sum=t。没有count cutoff、QAcase颜色、recipeoverride或reference修订。

从sum0/comp0起，有穷正常IEEE情况下第一步comp0、第二步sum仍原a+b，所以该**有限2SPP历史sum**有机会自然完全保留。当前独立f32模型对0.3/0.6/0.9重复64：Kahanmean误差至多2.38418579e-8，原plain误差5.12599945e-7；数学候选可达原3e-7，不改64SPP。实际GPU编译/优化/初始化、subnormal/zero/巨大动态范围尚须真实验证，不能仅凭模型授通过。

读回按96真实字节解码，mean仍取Kahan.sum/count；不能额外用已知expectedRGB补值，不能将comp“最终再减”改变经典Kahan输出/早期兼容，也不能从来源材质直接重造rendered pixel。表示是GPU真实积分结果，不是修readback特例。

历史80prefix投影应逐字段或逐pixel前80真实byte流比较，明确它是兼容的历史字段，不称96完整记录就是80。新96完整诊断应保留comp；旧raw/reference文件保持。GPU96不能直接用一条COPY变成紧密80；可在QA只读iterator流写前80，也可独立显式GPUpack，但不得偷改采样/readback日程。优先不增加新GPUpackpass。

## 必须同步的所有权边界

- render/pathtrace/shaders/types.wgsl＋trace.wgsl：初始化/epochreset清comp；只有合法有限sample进入sum，失败invalid/count保持；拒绝comp非有限不能悄悄归零。
- tracer.rs的Rust私有Pixel/ReadbackTicket、allocate/new/resize、presentationfront/back/publish、denoise上传packedPixel、readbackrawbytes/decodedstride，display读取同struct。旧80原fieldoffset断言保持，newsize96明确；不新增storage槽。
- trace/display两ABI实际模块必须一致；不要盲改E8 scene_minimum_bytes中的80，那是**Light记录大小**而非Pixel。
- managed plan/knownmetadata/frame/upload/readback/resource leases必须按真正96capacity checked准入。+16B/pixel=20%内部pixelbuffer增量，涉及积累、两个展示、readback、旧新resize overlap。不得提高原device/view/caller总上限；超限返回真实BudgetExceeded，不虚报仍80。
- GPUmaxstoragebinding物理界限不变，96可能使原边界尺寸不再fit；这是需明确验证的能力变化，不能忽略或通过抬limit消失。已有128/256/512/1024及边界size检查、NoWake/qualifiedprofile也须受影响测试。
- 原RawGuide/coverage/actualsamples、Display/PNG/EXR、snapshotserial/epoch/latecancel保持；denoise上传新Pixelcomp必须0，不能沿用rawcomp污染派生图。
- Renderer算法/compiledshader摘要应更新描述新积分表示；Source/SavedRecipe/参数不覆盖。shader/pipeline cache完整identity原实测复验，Web异步编译/sharedFIFO/取消原回归维持。

## 重要变更与是否再请求许可

这是重要**内部GPU wire layout/预算**变更，需要在实施前给具体字段、stride、所有调用方、预算和回退范围设计记录。它不改变Project作者格式、ID、持久Recipe参数；按现已授权RT0–RT9逐版算法/精度修复范围可实施并保持原门，不因内部stride自动另开用户permission。

若实现必须改变公开Pixel80含义、持久格式/字段语义、放宽zeroULP或预算/3e-7门，那超出本候选边界，应先独立设计评审并说明真实冲突，不能藏在shader小修中。这里只给可行审计，不等于已批准任何超出范围的迁移。

## 最小回退版本与原门

一版只改积分表示/资源stride，不动BSDF/PDF/LUT/Source/recipe或参照。先CPU offset96/prefix80/checkedbudget、首2个任意有限贡献bit模型、epoch/reset/denoise/empty图资格；再实际M4Metal两ABI：

1. 当前冻结mirror原project/64SPP/0.3,0.6,0.9，maxAbs≤3e-7；sameShaderGUIDE/invalid/scopes。
2. 原8对完整Pixel80/2SPP原hash/全部field0ULP；真正captureprefix，不修改oldWGSL/raw。
3. 两ABI16SPP与continue/resize/pause/late readback的一致，knownradiometry/blackHDR/MaskBlend原门。
4. 原SSS64质量ratio≤0.25/mean≤0.015及全部原numerical门；它的新RGBA与旧高SPP可能变，记录精确差异与原门范围，不能把任何明确要求bit-exact的gate删掉。
5. 96buffer全部bytes/peak/current/reservation、oldnew overlap、failurecanceldrop、3scopeempty、NoWake真实资格和Web首编译/排空不变。

Cycles原mirrorproducer也在原3e-7失败；Cell修复成功不自动授该Cyclesreference合格。Reference错误独立保留，用原阈值重新校准/验证独立producer，或登记独立高精度analytic参照而明确旧Cycles未通过；不把sequentialf32预测值换成新的物理expected。
