# RT4g Extended8 核心独立只读复核

## 范围与结论

- 基线：`428c2484`，分支 `raytrace`，加本轮未提交 ABI WIP；已有调用方、shader、测试修改均未触碰。
- 复核路径：`render/src/pathtrace/{tracer.rs,job.rs,prepare.rs}`，相关 binding prefixes、CPU budget/FramePins 入口与测试源码。
- **本次范围未发现确定的新增实现缺陷。** 默认4、显式8、payload grouping、patch、pin及resize接线一致。
- 本轮没有编译或执行 CPU/GPU/CUA。主代理报告 CLI64²4SPP 的4/8 PNG逐bit一致、3项真实GPU回归通过；这是主代理运行证据，本报告没有独立重跑或据此扩大收益结论。

## 1. payload与LUT

`prepare.rs:127–156` 的 `gpu_scene_bytes` 返回 borrowed slice，无新 Vec 或永久payload副本：

| ABI | buffer index | canonical owner |
| --- | --- | --- |
| Compact4 | 0 / 1 / 2 | triangles / packed records /全部texels |
| Extended8 | 0 / 1 / 2 / 3 / 4 | triangles / nodes / instances / materials / lights |
| Extended8 | 5 / 6 | texels去掉energy尾部 / energy尾部 |

`records`恰由typed nodes/instances/materials/lights拼接。定义 T=triangles bytes，R=这些typed records之和，X=texture+HDR，E=energy，则两ABI有效上传均为 `T+R+X+E`。Extended没有上传packed records，也没有把LUT同时包含在texture/HDR buffer和energy buffer中。

`bsdf_table_offset`：Compact为texels.len()-BSDF_ENERGY_TEXELS，Extended为0。prepare在HDR后追加energy，故Compact位置保持原语义。Extended prefix直接读独立 `energy_coefficients[index]`；uniform env.w与之相符。

私有 `abi_bytes_tests.rs` 已覆盖slice拼接、总字节、指针alias、LUT边界及空light有效载荷。该测试源码的期望与上述字节账式一致；本轮未执行。

## 2. 实际buffer/上传预算

`tracer.rs:662–850,1443–1511,1672–1694`：

- old `new`显式转Compact4；Extended请求在actual device storage<8时先返回Err，不注册consumer/分配scene buffer，不静默降级。
- 3/7 scene buffers对应Pixel binding4/8，layout与dispatch均来自实际scene_buffers长度；Extended prefix的bindings1..8对应一致。
- Extended最小分配 `[288,48,160,320,80,16,16]`。空light有效payload是0，GPU buffer仍80B，租约按80B计费；`upload_total`只计有效payload，正确跳过空segment。有效上传字节相等不意味着GPU驻留完全相等：独立空light最小buffer是实际额外分配。
- 每个allocate_buffer先在同DeviceResources/consumer预算reserve实际bytes；128MiB/设备binding检查、max_buffer_size及原512MiB consumer限制未放宽。
- advance_upload按3/7段统一执行，offset/base遍历空段正确；chunk受upload、cpu_prepare余量及4MiB共同限制，copy计数4B对齐。
- 每chunk调用reserve_dynamic_upload、report_cpu_prepared并pin staging lease。新ABI没有逃过原FrameResourceBudget工作量约束。
- pending upload只在receipt成功时推进uploaded；abandoned receipt保持原offset以便重传。所有immutable scene lease及Pixel由pin函数保活。

## 3. 材质、reuse与resize

`tracer.rs:1337–1426`：Compact补丁目标scene_buffers[1]，offset=`16*(material_record_base+20*material+2)`；Extended目标scene_buffers[3]，offset=`320*material+32`。均指向同一16B factors记录，原normalScale/alpha字段与receipt确认策略保持。

成功receipt仅移除仍等于已提交值的request；新slider值不被旧completion覆盖。abandoned encoder保留patch request。prepare canonical materials/packed records不被补丁写入，后续CPU digest保持base source。

`job.rs:91–148` 将ABI传至tracer并代理actual_abi；`tracer.rs:868–901` 的resize只替换增长的Pixel buffer，不重建scene/pipeline，也不改变actualABI、initial upload进度或材料GPU补丁。缩小尺寸复用容量并保留旧完成front的既有策略。

新旧tracer同时存在时各自GPU资源获得独立lease，设备总账累加；旧提交的FramePins继续保留旧资源。resize先准入replacement再替换旧accumulation，旧资源在途时仍计费；失败不先丢旧buffer。

## 4. CPU owner与记账口径

tracer持有 `Arc<PreparedScene>`，slice借用不产生CPU payload新owner。Arena `cpu_prepare.rs:29–45` 用同一prepared Arc登记实际retained布局；CpuBudget keeper在其它owner仍引用时保留charge，tracer逃逸的Arc也参与这一strong ownership。因此换8没有重复登记或漏掉一份新payload分配。

FrameResourceBudget的cpu_prepared_bytes是每帧工作量admission，不是Rust进程resident内存统计。现有material patch临时metadata Vec/Map、wgpu/driver staging与allocator开销的排除/原有计账口径没有因8而改变；不能把report_cpu_prepared解释为全部RSS上界。核心仍由Host负责CPUDataOwner/来源admission，没有新建平行预算机制。

## 当前证据范围与未独立验证部分

测试源码的3个GPU case覆盖EXACT8下两采样档的完整fixture、材质/镜头复用/resize及EXACT4显式拒绝与默认Compact运行。主代理已报告这3项实际通过。

本次只读审查没有独立测量性能、GPU租约在途释放峰值或驱动内存；没有独立运行abandoned material/upload encoder、低动态预算逐chunk重传、初始化资源不足及旧新tracer同时在途的故障测试。上述失败路径源码继续复用原receipt/lease机制；这些未运行项不能作为已确认缺陷或已通过证据。

结论仅支持本轮接线完整性，不主张Extended8收益或默认切换。
