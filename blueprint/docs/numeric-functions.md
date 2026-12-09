# 有界数值函数

`NumericFunctionSelector`用稳定ExportId和x/y/valid PortId选择一个普通Function。
`checked_numeric_function`复用PreparedProgram，递归校验完整调用闭包，不引入另一个求值器。
签名只接受最多32个Number输入、一个Number输出及可选Boolean有效性输出。
其余输入必须提供精确、有限的参数快照；运行不读取变量、Widget或外部状态。

允许参数、常量、标量局部变量、算术/比较、Branch/Return及已资格化的本地调用；
LibraryCall必须是正式内置实现的确定性Compute Function，且全部端口为数值/Boolean。
GetVariable/SetVariable、Host、Query/Write、资源、随机、时钟、任务、暂停、集合等拒绝。
Pure声明本身不足以证明符合绘图资格。资格遍历有4096节点、64层深度预算并拒绝递归。
失败保留真实SourceLocation，不能把系统故障当作函数定义域空点。

`cell_runtime::RunSession::numeric_function`为已安装实例创建不透明能力，弱持有同一份
canonical PreparedProgram。`begin_numeric_batch`冻结参数和有限x数组，通过正常tick调度，
共享Owner时间片、每tick步数/分配和Run内存上限。默认每批4096点、累计100000步、4MiB
逻辑保留预算、最多8个并发批；逐样本不重置累计预算，输入Vec真实capacity也受限。
结果必须经专用`take_numeric_batch_result`领取，不使用可能淘汰的普通完成诊断窗口。
取消、关闭Owner、实例退休和Stop释放对应作业；旧能力不能跨实例或恢复已停止Run。
记账字节是逻辑预算，不代表进程RSS。

数学库位于Player的`org.cell.math`，Native/Web共用同一Function SDK catalog与LibraryCall。
sin/cos/tan、exp/ln/log/pow、sqrt/abs/floor/ceil和角度转换提供严格有限实数结果。
try_divide/try_multiply/try_exp/try_sqrt/try_log/try_pow返回`result,valid`，无效结果使用有限0占位。
0的0次幂、零的负次幂和负底数的非整数次幂无效；对数底数须为正且不等于1。
严格业务错误保留真实库错误与作者节点；只有显式valid=false才表示采样空点。

`math::plot::FunctionSampler::next_batch`一次请求最多256个独立x，按返回顺序submit结果。
未提交请求重复返回，0请求不推进，剩余总预算限制波次大小。它不持有VM或函数，
因此相同采样算法也能用于纯Rust Plot。跨波次总步骤/内存由上层协调器累计，不能每波重置。

实施及Native/Web证据见[五阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/plot-implementation-progress.md)。
