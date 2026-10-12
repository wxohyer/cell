# V05P 当前源与 Native 保存重开独立只读复核 03

- 当前 Git HEAD：`541fde2b7f328f46aad25413ff60672ef61c1fef`。
- 初始 observed02 二十文件封存的追溯基线：`cba56f97799d4ba02b9a99575c54846bca51d8a4`；两者明确区分。
- 只读源码、现存产物与收据；没有运行 Cargo/GPU/GUI，没有修改仓库、矩阵脚本、原参考或 producer。

## 结论

**当前补偿实现未见验收特例、门限放宽或生产 Pixel consumer 遗漏。二十封存文件当前 SHA 全部相等。** 发现两份测试的预算上界仍按旧80字节估算，Root 已修正四处；这两份受影响回归仍待其独占运行后闭合，不提前授全范围通过。

1. `types.wgsl` 的 Kahan helper 对所有合法 radiance RGBA 统一执行，不读取场景名、镜面颜色、64SPP或测试环境变量；原16,777,216计数上限未改。四次向量观测对应每样本16次scalar Store/Load roundtrip，32整数atomic操作。复用既有64槽256B workgroup数组，各64线程入口以id.x%64独占lane，无cross-lane通信。
2. `trace_main` 与 Controlled R1 使用同一累计helper与lane初始化；epoch清零、派生降噪上传补偿为零。非法累计不写sum/compensation，沿invalid/fault路径计数。CPU读回按96字节并检查补偿有限。独立resolve补齐96 stride，原sum/count平均与显示数学未改。
3. 正式tracer分配、展示、复制、staging/readback、派生上传、在途租约使用`size_of::<Pixel>()=96`。原前80字段/偏移不变，尾16单独保存；Light80/历史fixture80不是遗漏。Compact4/Extended8槽数、device/caller limits未变，账本不宣称driverphysicalVRAM。
4. Material32-v8 fixture SHA仍为原`2588986c…`/`01b9da54…`。归档replay补入四个false constants：先验证四场景真实中性`TraceTransportSpecialization`，并核对正式profile的Thin/Coat/Advanced三false；Solid=false与原默认一致。它纠正原replay未传正式specialization、走shader defaults的错误，未改历史shader、候选shader、原门或作者输入。整个replay模块仅`cfg(all(test,notwasm))`。
5. 独立从实际96B存储逐记录投影：8对 ×256pixel，前80完整字段均与v7、正确specialization v8、原accepted archive逐字节相等；count2/invalid0；补偿尾归档相符且全有限。没有把96B全部称为旧完整80B，也没有重造oracle像素。

## 发现与修复边界

`render/tests/pathtrace_clearcoat_jobs.rs`与`pathtrace_thin_jobs.rs`的forecast及实际resident预检原来各两处`6*16*16*80`，每处少计24,576B。Root已改为`ACCUMULATION_PIXEL_BYTES`，原512KiB GPU payload和32KiB upload门保持。复核实际diff只改变该大小表达式，没有提高quota或改质量。两个文件SHA单列在JSON，不冒充初始二十文件seal。其CPU/--no-run及两项正式ignoredGPU结果由Root补齐。

另外`pathtrace_job.rs`精确upload fee从旧81,944改为真实98,328字节（1024×96+24），独立原门收据保留旧失败，拒绝/重试/pending语义不变；这个额外测试文件也单列SHA。

## Native 保存与重开

- 复核`save-03.json`/`reopen-03.json`：Root实际CUA Draft X3.125 → Apply → Save，正常退出pid29061，重开同signed app pid29687。两次实际64/64与X3.125为Root CUA观察收据；本审计没有重新操作窗口，不伪称有独立归档截图。
- 独立遍历Native项目Content与before清单：仅`Subsurface.cellrenderrecipe`改变，无新增Content，其余作品内容全等。将旧CAS recipe的camera.x替换为3.125后与新recipe对象完全相等，未改变原128²/64SPP/seed0/Sobol4/bounces32/EV0/环境和Model pins。
- 新recipe SHA=`545141daf5028de7cb31a6b1ba14d0bddb19496fadcd1ba73c77a2de152d5c14`；Content与CAS blob字节相等，HEAD catalog SHA正确，current_revision所指content blob相同、消息“保存项目”。
- runtime.log逐PID均有“Editor run returned normally”；两PID真实Solid key8/Advanced=false、source_bytes268183。当前签名binary SHA与package-proof相符，实际binary包含已封存Compact4/Extended8候选和96B resolve源。package-proof的GUI_executed=false是打包时收据；后续真实运行另由runtime/save/reopen收据证明，不能把打包状态当作后来未运行。

## 未授范围

- 候选344矩阵及共同原参考指标仍在运行/待最终证书，不由本只读源码审计授性能、bias或adoption。
- 两份刚修预算的测试需要Root受影响CPU与正式GPU回归；不因此重跑已冻结生产矩阵。
- Native视觉64/X3.125来自Root实际CUA；本审计不新增独立截图、AX、raw count64证据。
- 整体RSS/CPU512Mi、driver physicalVRAM、跨平台或高SPP旧新bitwise不由此授通过；历史zeroULP仍是原2SPP/full80字段门。

所有核对的当前SHA、Native publication身份和8对实际raw结果见同名JSON。原失败尝试与历史证据保持。
