# 三编辑器跨平台能力矩阵（R6）

> 此表为目标设计，不能作为已实现能力。当前所有后端的实验 Journal Session 入口均禁用，
> 返回 Unsupported；实施状态见[纠正记录](property-refactor-correction.md)。

日期：2026-09-19。状态：R6 基础门禁已落地，真实 Web/Windows/macOS 窗口证据仍需在对应环境采集。

R6 不增加 GUI 专用写路径。Native、Web 和 Remote 继续共享 Project Command、作者 revision、
权限、关系证明和 Applied 语义；平台只声明调度、存储和耐久能力。

| 能力 | Desktop | Web / IndexedDB | Web / OPFS | Remote |
| --- | --- | --- | --- | --- |
| 原位局部 Delta | 支持 | 支持 | 支持 | 由服务端支持后声明 |
| 旧 `.cell` 读取 | 支持 | 支持 | 支持 | 服务端转换 |
| 原子 Head 切换 | 文件原子替换 | 事务提交 | 原子替换能力需探测 | 服务端事务 |
| 独立耐久栅栏 | fsync/目录同步 | 浏览器事务提交语义 | 后端能力依实现 | 服务端提交边界 |
| Delta Journal R7 | 需格式 epoch 批准 | 需 IndexedDB schema 迁移 | 需 OPFS 恢复协议 | 需服务端协议版本 |
| 窗口级输入验收 | 原生窗口 | 真实浏览器页面 | 真实浏览器页面 | 远端宿主 |

任何平台在能力未知、事务中断或关闭重开无法证明时，必须返回 Unsupported/RecoveryRequired，
不能把内存候选标作 Applied。R7 Journal 未启用前，所有平台继续使用旧发布器。

施工检查统一使用锁定依赖、同一语义命令和相同身份回归；编译目标不代替实际浏览器窗口验收。
