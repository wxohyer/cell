# M6B2c 公开 UI Number 双端验收

日期：2026-10-17。本版分层机器门、Native/Web v1实际功能运行与保存冷重开已完成。
Native完整作者操作/Query证据与Web实际页面证据分别列明；Web同选/UndoRedo未执行，
没有Web完整作者Query，不以Native或自动化结果冒称这些Web操作已做。提交身份以Git记录为准。

本版为可信内置 `org.cell.ui_public_property` / `cell-ui-public-property-1` 的公开 Number
读取 Query 和写入 Task。作者引用正式 UI Resource 的完整公开 Property import，目标为真实
Owner/Instance Handle；读写复用原 Runtime 公开接口、目标 FIFO、typed 回执、grant 与来源校验。
它不代表任意 guest Host、同步 WASM Function 或实例池已经验收。

`products-accepted-v1.json`保留Native可执行文件、Bridge、Info.plist及Web index/JS/WASM的
实际SHA。HTTP18131所服务index与冻结产品逐字相等，COOP/COEP响应头及实际Web Run后缀
同时记录；产品二进制身份不等同于提交时全部文档字节，也不补称未执行的Web作者操作。

## 自动化与产品

结果来自 `machine-gates-summary.json` 及 `gates/` 原始日志；每门 watch 前后
`source_equal=true`。专项可能重叠，不相加。以下 passed / failed / ignored 分别记录：

| 层 | 最终结果与限制 |
| --- | --- |
| Definition | Host context 专项 16/0/0 |
| SDK / macros | 公开 Number Task 1/0/0；宏 7/0/0 |
| Core / Runtime | 修后 214/0/0、262/0/0；初次编译红保留 |
| Editor / Frontend | 修后 97/0/0、268/0/2；Editor 原96/1保留 |
| App public Number | 8/0/0 = 6 项功能 + 1 项 SDK factory + 1 项默认未启用的导出 no-op；不把8项都当功能或实际导出 |
| 元数据 / 撤权政策 / B2b 绑定 | 分别 3/0/0、1/0/0、3/0/0 |
| 显式 QA 导出 | 独立启用后 1/0/0，正式 QA 项目回执保留 |
| wasm 与产品 | wasm all-targets、Native v1、Bridge v1、Web v1 构建 exit0；构建不替代窗口运行 |

原红与修补分列：Core 参数/测试导入接缝、Editor 真实错误原因、App Observe 正式入口，
以及 Name 作者输出 pin `out`→真实 `value`。App Observe 修后曾实跑2/6，最终作者 pin 修后8/0；
没有通过放宽生产授权或 FIFO 解决测试。未重跑当前完整 App 全量门。

原 raw 日志无损 gzip 归档，裁剪 meta 保留原 meta SHA、实际 argv/cwd/head/exit、watch 清单
摘要、选定源 hash 与日志 SHA，不复制全部约2MB meta。构建时 HEAD 为既有 `e14b555e…`，
B2c 为集成中的实际工作树；HEAD 本身不代表完整源码。`source-correspondence.json` 按真实 cwd
归一比较 Native/Bridge/Web 重叠源，Web App watch 不冒称覆盖完整 workspace。

## Native v1 实际证据

原项目 `NativePublicNumberQA.cell`。完整 Domain Query、原命令回执、真实 UI 截图分别留存：

1. 同选前后整份 Query result 相等；SaveValidated 确认 History0/0、Cursor seq0。
   清空公开 import 使D43→44；Undo/Redo/Undo后保存P4/D43 clean，完整69节点恢复初始，
   History undo0/redo1、Cursor seq4。Project Revision 发生保存变更，因此仅声明全部节点恢复，
   不把保存前后整份 Query 说成相等。
2. Escape 取消剩余 UI Draft 后 full Query 不变，RunProject 成功。真实 RootButton 需
   Bridge Focus→重新 Observe→Activate；不跳过原焦点许可。
3. 正向实际激活后，两份真实 child UI 具有不同 Owner；`run.interfaces` 返回42.5/0，
   `native-positive.jpg`保留实际界面。Stop 后 Root/Child 完整 Query 分别与运行前精确相等。
4. 在启动前撤销 write，实际点击后两端值0/0，产生原 `ui_public_property_revoked` Host诊断；
   新 Run 启动前撤销 read，实际点击后42.5/0，说明写入已提交而后续读被拒。两项各有截图和
   完整公开接口回执；当时 `faulted_instances=0`、UI仍Ready，不写成实例Faulted。
5. 旧 generation 的 write 撤权拒绝；当前 generation2 的 write 撤权成功至3、read/write均false；
   再建新 Run 回到 generation1、两项true。各 Stop 后 Root/Child 完整 Query 不变。
6. 原进程退出后，新 instance `e7c407c5…` 冷开，最初P4/D43 Root与Child完整Query分别
   与退出前精确相等、clean；冷SaveValidated为History0/0、Cursor seq0。实际ready截图为
   `native-cold-import-ready.jpg`，可见`1.Number`、13nodes/18wires；早期
   `native-cold-import.jpg`是尚未呈现的空白旧帧，不作验收图。
7. 随后出现一笔未归因的同正文作者事务：P4→P5、D43→44、Cursor seq1、undo1；69个
   semantic nodes仍精确相同。原publication archive审计确认四份blob中Root/Child正文
   hash前后不变，Preserve后台保存只发布此前已dirty事务；缺少原Command/recovery材料，
   不能归因Selector、popup、用户或zoom，也不擅自Undo该事务。
8. 另从fresh P5/D44独立执行实际popup Open→Escape，前后整份Query result精确相等；
   before/after SaveValidated均为History undo1/redo0、Cursor seq1。此独立取消证据与前述
   未归因事务分列，不能把早先标签`after-popup-cancel`当作因果证明。

派生比较见 `native-v1/author-comparisons.json`；原始完整查询包含 `next_cursor=null`，
可复核69节点及运行不写作者。Domain Query 不代替未读取的持久正文原字节。

## Web 实际运行与保存冷开

Web v1 已正式导入31个文件。实际RunProject后激活主按钮一次，页面可见3个UI按钮，
Console显示42.5和0；正向Run后缀`559e3434f5d9`，截图`web-positive.jpg`。
启动前撤write的Run后缀`b82f5b10c876`，启动前撤read的Run后缀`7922a96c5d43`，
两项实际界面均显示原`cell.builtin.ui_public_property_revoked`，分别为
`web-write-revoked.jpg`与`web-read-revoked.jpg`。

Web点击Save后reload，再经File→Open Web选择确切项目
`project:01a1457d-07a9-7c60-b4e5-17ece25e0a6e`（public-number）。正式冷开New UI2.eui，
Logic为13nodes/18wires；新Run后缀`487a54c72aa9`实际点击Root一次，再见3个按钮与新Console
42.5/0。`web-cold-project-identity.jpg`、`web-cold-graph.jpg`、`web-cold-positive.jpg`
分别保留项目身份、冷图与新Run输出，本版Web保存冷开与实际运行出口通过。

Web没有完整Query/公开接口值回执，因此不从负向截图推断两个child的数值，不外推Native
代次/history/fullQuery结论。Web同选、Undo/Redo未做；Native对应操作与共享正式Command
自动化回归单列，不冒称全部Web作者操作已完成。实际Web操作、Run后缀与导入数量来自
中心运行记录，原截图独立留存；构建源对齐也不替代未执行的这些Web操作。

早期 attach 出现运输错误35及空白首帧，已有startup sample；后来同产品正常，不从现有
材料推断根因。Run起初受原DraftActive拒绝，经Escape后成功；Activate起初not_focused，
正式Focus并重新Observe后成功。验收客户端曾错误等待 `faulted_instances==1`，产生128次
重复轮询；实际是Host诊断且UI仍Ready。仅在已保存确定终态后ack并恢复client自动ack，
不把该轮询/ack误判作生产缺陷，也不复制全部重复poll。

本目录只保留最小可复核集合。复制计划为 `evidence-copy-plan.json`；原日志压缩可逆，
大meta只保留可验证摘要，完整作者查询（大件亦为可逆gzip）、关键操作原request/terminal及Native/Web实际截图保留。
本版双端功能运行/保存冷开与上述明确的作者证据范围由中心复核；M6整体保持开放，
M6C–M6E候选不因B2c验收标为完成。
