# Native helper 可信资源策略（M6C4）

Main在C3d正式提交020c5e7f后接入原最小C4三生产文件，复用已封存signed88 Native产品及相关实测；本轮未重编/重跑，最终review/commit待Root。范围与精选原件见[C4证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-resource-policy-c4-2026-10-17/README.md)。本策略补充[C1监督](native-process-c1.md)和[真实profile helper](native-process-profiles.md)，不改变Job身份、协议、原admission/完成门或业务授权。

## 入口与失败封闭

`process::resource_policy::apply_trusted_helper_policy()`只在专用`cell-function-runner`的main最前调用，早于读取Job、解析模块、Engine和线程池。父App不调用该函数；策略为编译期常量，不读guest/项目配置，不使用父进程pre-exec回调。

每项分别取继承soft/hard与ceiling的较小值，设置后严格回读；更严格继承值不升高。任何系统调用、信号恢复或回读失败均在Job前固定stderr并exit71，不静默降级或带部分策略继续。父监督器仍消费异常退出/EOF，完整候选与实际reap门不变；不伪装声明Business错误。其它Unix当前Unsupported，非Unix/Wasm没有这条Native入口。

| 项目 | macOS | Linux | 限制 |
| --- | --- | --- | --- |
| CORE | soft/hard降0 | 同一源码路径 | 不生成core，不替代stderr/退出回执 |
| CPU | soft/hard最多30秒，恢复并解屏蔽SIGXCPU默认动作 | 同一安装/回读路径，实机未验 | 累计进程CPU，与prepare10s/execute2s/total12s wall及fuel独立 |
| NOFILE | soft/hard最多128 | 同一源码路径，实机未验 | 限后续分配，不是继承FD白名单，不关闭已有高FD |
| NPROC | 非root soft/hard降1，root明确拒绝 | 不设置 | 本机pthread/fork差异按原探针；不保证全部子孙隔离 |
| AS/RSS | 不安装 | 不安装 | 没有硬内存保证或新watchdog |

Linux NPROC涉及同UID线程，不能套用1阻止正常backend线程创建。本次没有Linux实际通过；macOS CPU效果依赖可信helper保持默认信号动作，不能把hard字段回读当抵抗任意Native代码的不可捕获kill。

## 原证据与当前继承

原9cd资源suite4和另raw4保持原head及预算：suite是算术1、OSparent2、默认noop1；rawCPU实际SIGXCPU24，fd/stricterfd/macOS pthread-fork按原断言通过。相关policy/std/libc/toolchain输入相等不等于整树/全artifact相等。C4真实profiles10、SDK5及App风险19另证实际helper/业务可用，不能用探针替代它们。

原signed88默认/继承FD32空Job controls均实际decoder70，说明启动安装/回读已先成功；并非validguest或失败71实验。父limit不变只量于Python launcher，不是GUI App。两轮Native实际业务/新进程cold、StopSave/history及监督exit0见精选证据。

Native2891有效源码输入与原88产品相等，cfgtest三个独立mod声明仅位置正规化；原编译pin/签名/源范围保留，不称新Main App全套。Wasm9059有效输入与C3d同一14文件fixed产品相同，继承C3d实际新字节Actorfirst/cold；不新Trunk，也不称浏览器执行了Native资源策略。

## 未覆盖与必要复测条件

GUI父App RLIMIT、实际GUI/注入failure71、生产30秒CPU终止、硬AS/RSS、完整FD/子孙/文件网络沙箱及Linux仍未测。只有真实policy/libc/target/helper/source/runtimeinput变化才运行最窄相关门，不无故重复已通过链；新门仍用locked/offline、原deadline/预算、原kill/reap和有意义断言。Web/Native实际运行、静态构建、组件探针及视觉分别记证，不互相代替。
