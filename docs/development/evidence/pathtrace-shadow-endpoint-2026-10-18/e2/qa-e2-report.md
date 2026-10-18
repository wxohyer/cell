# 独立 E2 验收

执行角色：GPT-6.1 Sol，轻度推理。源码目录 /Volumes/App/worktrees/da29/Cell，分支 codex/pathtrace-audit-fixes。各阶段源 HEAD 与全部 WGSL / 测试 SHA-256 见对应 *-source.json。

最终命令：cargo test --locked --offline -p render --features pathtrace --test pathtrace_shadow_endpoint -- --include-ignored --test-threads=1 --nocapture

最终 qa-e2-isolated-final：exit 0，6 passed / 0 failed / 0 ignored。其中 3 个普通 CPU 测试，3 个实际 GPU 测试（Apple M4 / Metal，Compact4 与 Extended8）。最终输出在 gpu/e2-isolated-final，原始日志 qa-e2-isolated-final.log，源快照 qa-e2-isolated-final-source.json。

覆盖：纯 Lambert、黑环境、halfwidth2/height1 宽角 mesh emitter 的 depth1 NEE / depth2 MIS，独立 f64 积分与原 2% 阈值；同 instance 实际 opaque admission probe 的 1e-5/1e-6 近端真实三角形命中、选中远端 primitive 精确排除与其它 instance 不误排；单/双面 mesh、analytic rectangle、point/spot 的前后真实挡板；directional 与 environment 的远挡板。environment 有限 square 遮挡使用独立 f64 剩余积分 BASE*(1-factor)，directional 使用 BASE/pi。

几何：核心 mesh/rectangle 仍用原 quad 挡板；仅 point/spot 前后挡板改为覆盖同一 square 的单三角形，隔离共享边候选。环境远挡板保留 square（z10，半宽20）。所有近端世界 gap 保持 1e-5，黑断言和原物理阈值未放宽。

保留问题：qa-e2-fixed 显示原 quad 的 point/spot 前挡板有约 20.2% 漏光。实现负责人和独立 QA 认为共享对角线附近 Moller 双拒是候选原因，尚未通过专门回归证实；本次未修复，不称该原始夹具无效。原始日志与 gpu/e2-fixed 全部保留。

已解决问题：qa-e2-all 首次实际 Metal 创建管线失败，生产向量 bitcast 生成 packed_float3 到 uint3 不同大小转换；生产负责人改逐分量检查后实际 GPU 编译通过。原失败日志保留。

范围限制：本报告未覆盖最终 Native 包 computer use、Web、保存重开、Alpha/Solid transport。定向 probe 只对 opaque 实际 admission 做断言，固定 record adapter 与不执行 Alpha/Solid 分支已在测试注明。没有修改生产文件或提交。


## 后续修前/修后 quad 诊断（更新上述候选归类）

运行 qa_replay_point_quad.py，完整备份五个候选 shader，临时回放 538650fa 后 finally 恢复，并再次运行当前源码。point-quad-replay.json 确认 restore_conflicts=[]、candidate_restored=true、candidate_unchanged_after=true。脚本自身 exit0 只说明回放/恢复完成。

同一原 quad、相同物理阈值：旧源码 qa-point-quad-before exit0，当前 qa-point-quad-after exit101。point/spot 与两 ABI 完全一致：旧 mean RGB=[0.0000582842037602,0.0000874263023434,0.0001165684075204]，29/1024 非零像素，maxRGB=0.00795773044；新 mean RGB=[0.0257421992062,0.0386132972642,0.0514843984124]，541/1024 非零像素，maxRGB=0.15915489197。见 point-quad-pixel-comparison.json 与 gpu/point-quad-before、gpu/point-quad-after。

结论：旧已有少量共享边漏光，但当前连接输入使平均漏光放大约442倍，旧均值门槛通过、当前失败，属于必须处理的回归风险。不能仅依据三角形求交源码未变而称已有问题。已用 followup_task 启动生产负责人修复，并同步主代理；最终隔离fixture 6pass不覆盖此回归，不构成全范围放行。


## 真实 q 修复后正式门（最新结果）

qa-e2-q-full：exit0，6passed/0failed/0ignored（3CPU+3实际GPU，Apple M4 Metal，Compact4/Extended8）。本轮正式默认恢复原 quad point/spot 黑门，单triangle仅显式 CELL_SHADOW_ENDPOINT_POINT_SINGLE=1 隔离正例，CELL_SHADOW_ENDPOINT_POINT_QUAD=1 强制quad；POINT_ONLY仍诊断可用。运行环境清除了三个诊断变量。

point/spot 原 quad near gap1e-5 两 ABI 均精确 RGB0，旧29/1024、新修前541/1024非零像素在正式门中均消除。宽角 depth1 R=.33132865629158914、depth2 R=.33261134836357087，独立目标 .33241160112095147，原2%阈值通过。

定向 probe 已删除 solid_triangle_hit stub，使用完整 production solid_precision.wgsl（workgroup atomic lane scratch）与实际 solid_qsign/solid_edge/plane/scaled/crossing/triangle 函数。入口设置 solid_lane_index=id.x%64。u/v/hypotenuse 的近边内侧与精确共享边命中；外侧 1e-8 / 1.2e-7 严格 miss；exclusive maximum 与负 t miss；t0结果0，非positive blocker。same-instance gap1e-5/1e-6仍命中near且只排selected远primitive。

最新日志 qa-e2-q-full.log，raw gpu/e2-q-full，源 SHA qa-e2-q-full-source.json。先前qa-e2-all/qa-e2-fixed及旧source replay都保留，作为发现及修复证据。当前结果覆盖quad回归；最终Native包computer use、Web、Alpha/Solid transport整体仍未由本代理验证。
