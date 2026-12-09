# ADR-0038：命令结果事实与详情分层

- 状态：Accepted，接续用户于2026-10-27授权的P3-R3-C；实现与实际验收分层登记。
- 日期：2026-10-27
- 范围：正式reference项目的原CID事实、详情退休、查询与Host回执防重；不做物理GC、旧格式结果迁移、界面刷新或Preview优化。

## 原事实与唯一权威

保留`Runtime.results`指向原不可变`TerminalResult`，不重写TerminalRef或另建持久结果账。
CID、完整输入binding、原终态、ordinal、revision、from/to和history摘要是结果事实；
原Request/Diff引用继续作为内容承诺。RAM查找表只由已验证原Terminal派生，不成为作者状态。
原结果索引和完整前缀相等关系继续受WAL、CP与Save proof验证，不改变持久Role、版本或wire结构。

同CID同binding可以交付仍可用的原结果；详情不可用时返回明确`ResultDetailsExpired`并保留
原事实，不重做reducer、分配身份、创建plan或重新发布。同CID不同binding在副作用前拒绝。
查询没有事实时返回Unknown，不表示NotApplied或允许重试。真空选择Save仍是既有Validated
验证结果，不自动新增持久Terminal；它与Author NoOp的持久ResultOnly事实分别说明。

## 详情边界与保留费用

沿正式Save产生的现有水位退役详情，不新增任意改水位的写入口。持久水位仍等于本次Save的
WAL ordinal；详情退休条件严格为`result.ordinal < watermark`，当前Save自身保留到下一次Save，
使原完成的首次正常交付仍可读。普通WAL保持水位，Save验证水位来源，CP将当前水位绑定实际
最新Save proof（没有proof时为零）；不能凭伪造的高水位跳过对象验证。

原CID事实继续有限保留：4096条及16MiB逻辑字节上限；详情另计仍有效的Request/Diff费用，
不把Terminal重复收费。达到事实容量时背压，不能清CID集合后继续接受。此为有界O(N)保留，
不是无限幂等或实际RSS承诺。

冷开对水位之前的结果只保小事实，不为公共结果详情重新加载Request/Diff。未覆盖WAL、历史、
最新Save proof及冻结N/tail/M仍须读取各自必需材料；结果Expired不授权删除这些对象。本片
不做物理GC。原256条交付缓存淘汰也必须明确报告详情不可用，不能遗忘已接受CID。

## 查询与当前权限

`ProjectCommandResultQuery`携带原Author或Save完整输入；不能用调用方摘要或principal文本
充当授权。实际Provider绑定主体、项目、完整输入hash和当前读权限均须校验，错误不能伪装成
Unknown或Expired。正式prepare窗口可有界导出`result_query`；预算不足只省略查询材料，不
降低原作者命令容量或改变执行结果。

同步查询只观察已验证小事实及现有详情缓存，不读CAS或启动writer。结果分为Unknown，或
Settled加Available/Expired详情。过期详情不能由空Diff、当前Saved或当前作者正文替代。
已确认的typed作者/Save回执缓存每次读取均按原Session和CID复核当前权限/详情可用性；弱引用
不能保活旧writer。正式reference不以Unsupported放行；明确LegacySession只沿原旧格式缓存
合同，不据此声称旧格式已有持久结果事实。prepare、Rejected及普通查询缓存的既有边界单列。

## Host回执与对外入口

Host operation UUID和Core CID分别保留。正文TTL到期成为PayloadExpired，用户显式ACK成为
Acknowledged；两者小事实在同一startup内不再按TTL删除。沿现有4096预留背压，每条摘要最多
1024字节；摘要载荷总上限4MiB不等于Host总驻留。旧UUID不能因正文过期再次进入执行或
重新分配Core CID。跨重启由原instance/startup合同拒绝旧envelope，不宣称Host UUID持久去重。

Native/Headless复用现有CLI原始request入口，新增唯一typed`session_result`读请求。
`cell.command_result` v1是只读传输信封，完整保留Core状态，不是执行或持久发布证明。
已知效果加Expired映射正文不可用，不变成未执行；Unknown保持协调要求及禁止盲重发。
Web只在既有显式诊断桥内复用同Port和同结果转换，不新增Principal、writer或过期状态。

## 阶段验收

用户本轮进一步明确以CLI/无界面事务核心收口，保留现有实现，暂不运行Native/Web GUI、
属性面板或渲染交互验收。界面接线保留但验收另开阶段，不用此前GUI证据冒称本片通过。
实现、编译、Native真实文件/真实浏览器IDB测试及正式CLI无界面冷开分别登记在
[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。冷开、撤权、预算、伪水位与原
CID重交须保原作者/Saved/历史及HEAD/CAS；Host测试不能替代Core和真实后端证据。
后续真实进程故障与Host时序门仍按R3-D推进，界面刷新与Preview保持独立范围。
