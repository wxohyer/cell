# RT4c：随机 Alpha 的来源身份

日期2026-10-07，基线`cae347c2`，Apple M4 / Metal。

## 问题与修复

随机Alpha的旧hash使用prepared triangle／instance数组索引。BVH构建重排完整payload后，
同一来源候选的接受决定会改变；源几何没有改变也会改变覆盖噪声，影响后续加速结构对照。

利用既有triangle `normals[0].w`存该mesh**过滤前raw triangle ordinal**，source instance使用
既有`meta[3]`。raw上限200000，小于2²⁴，f32序号精确；法线仍只消费xyz，
GpuTriangle288 bytes／GpuInstance160 bytes和四storage ABI不变，无新增heap／binding。
Blend候选hash改用这两个来源地址，Hit和emitter lookup继续使用prepared索引。
Prepared／Renderer profile明确更新，旧严格快照拒绝；作者格式与引用未改变。

## Before / After 真实 GPU

[gpu-before.log](gpu-before.log)：新增重排不变量回归在旧hash下**按预期失败**，
1205 / 3072条固定射线的closest／shadow／direct-BLAS来源签名不同。
[gpu-after.log](gpu-after.log)：新hash下差异**0 / 3072**，3项GPU门禁全部通过。

4个不同z与alpha(.125,.375,.625,.875)的Blend面共用单叶BLAS，两个不重叠实例共用单叶TLAS；
tri排列[2,0,3,1]、instances互换；node字节、叶range、root不改，只repack完整records。
每实例512seed×3射线，含正／背向与primary/nonprimary。两个布局先分别核对全扫描，
再逐bit核对来源instance、来源triangle、distance／bary、shadow和direct-BLAS。
所有instance／triangle都有实际hit，非空场景的自洽比较。

另2598ray closest／BLAS／shadow全扫描及4个简单f64参考依旧通过。
同布局大回归仍共用accepted_triangle，不能由此宣称全部triangle solver watertight。

## 收尾验证

| 层次 | 结果 | 证据 |
| --- | --- | --- |
| 来源身份CPU | 1通过，过滤序号空洞、payload颜色、7源实例、容量与ABI | [source-cpu.log](source-cpu.log) |
| GPU显式门禁 | 3通过：2598ray、3072重排ray、4简单f64例 | [gpu-after.log](gpu-after.log) |
| Core相关回归 | preparation9、Job17、sampling5、shader1通过 | [render.log](render.log) |
| Arena | 108通过／5ignored，含新旧profile拒绝与严格roundtrip | [arena.log](arena.log) |
| Native | 两个bins构建通过；未新增窗口视觉验收 | [native-build.log](native-build.log) |
| Wasm | Core lib与Arena lib/headless编译通过；未浏览器运行 | [core-wasm.log](core-wasm.log)、[arena-wasm.log](arena-wasm.log) |
| CLI实际Metal | Cornell新来源／新配方回放PNG＋4NPY一致，亦与M33不透明结果一致 | [cli-summary.json](cli-summary.json) |
| 旧严格配方 | exit1，无PNG发布，明确renderer/input profile不同 | [拒绝原文](old-profile-rejected.txt) |

新[配方](source-recipe.json)已实际回放；其bytes有意不同于旧档案。
[CLI复现脚本](source-identity-cli.py)与完整运行数据位于
`/Volumes/App/codex/Cell-raytrace-qa/rt4a/`，包括冻结binary和NPY。
环境检查确认LFS实体化，无failure；docs／fmt／diff检查在提交前执行。

## 范围与停止点

来源身份只在同一冻结TraceScene／raw顺序中稳定，不是跨作者拓扑变更的持久Cell ID。
它解决候选Alpha随机地址，不保证重排后全部beauty逐bit相同：距离平局的winner、
emitter排序／CDF及浮点路径仍可能变化。Blend也不表示玻璃输运。

当前生产仍中位数BVH2／Compact4，SAH尚未接线或测试。按用户本轮停止要求，
独立SAH草稿保存于`/Volumes/App/codex/Cell-raytrace-qa/rt4a/bvh-sah-draft.rs`，
RT5只读入口盘点保存于`/Volumes/App/codex/Cell-raytrace-qa/rt5-inventory.md`。
提交本段后停止；RT3剩余、SAH及RT5–RT9没有因此完成。
