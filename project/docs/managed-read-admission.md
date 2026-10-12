# Project 首次读取的可选已知布局准入

本版提供caller-owned数值端口，Project不拥有第二账本，不依赖editor_resources、render或App。
权限、Project ID/Revision、只读/Writer、Catalog/Session发布与恢复继续原正式内核。

## 入口与拒绝

`DesktopProjectStoreProvider::new_with_read_admission(handle)`在Provider已知inline布局构造前
调用ProviderControl；原new/with_user_state_root没有此资格。
`open_project_with_read_admission(locator,mode,Some(handle))`返回同步Result再返回原类型Future：
先核ReadOnly及实际constructor handle，inline构建future、以实际sizeof_val加Boxhandle布局
准入后才Box::pin。配额拒绝不会分配未准入的错误Future。None继续原open_project。
未实现Provider的Some明确Unsupported，不会静默退回无准入；本版Some仅Native/ReadOnly。

Registry要求请求handle与Session真实保存handle相同。旧None或foreign Session不能重新贴资格；
原None仍复用原Session/writer规则。CLI使用fresh私有Provider。预算callback不持Registry/Session锁；
并发候选输掉时也先退出Registry锁再核handle/退休候选。Native Session最后一个字段保活handle，
其余实际Session owners先退休；公开payload/Weak/async尾部仍须独立证明。

## 原始读取

DB Workspace用genericmanifest reader callback走同一topology/Serde/validate inner，DB不引入Project
依赖。Some的初次/重验证manifest和before/revalidation HEAD使用同FD有限reader。
Manifest原Workspace没有64KiB gate，本版不添加它；同512Mi caller域按实际metadata N拒绝
不足空间。settings的64KiB规则仍只属于原settings入口。

Head保持ProjectPublisher原64KiB输入cap，Some在已知raw分配前检查；None原读后检查保持。
PublisherSome经原Storage metadata/路径/symlink/bytebudget读取，不用原生fd旁路Storage权限/路径规则。
Native fd helper拒非regularfile、checkedusize、实际Vec capacity、exactread、增长/截断/metadata变化。
准入只含明确typedraw/controls，不把输入长度当JSONowned graph。

配额/overflow以ProjectReadAdmissionError和ProjectCommitError::ReadAdmission传播；它们是
BudgetExceeded/Unsupported，不是RecoveryRequired或未知Storage budget0。Head原坏格式/cap
仍按原Project校验拒绝，没有为预算错误触发恢复写。

## 同域与当前范围

App适配同一既有managed keeper，在keeper mutex内checked追加已知金额，不能read snapshot
然后另加导致并发少计。原entry+C0+后续factory峰值仍atomic cover，domaincontrol独立计一次。
ProjectHandle包caller已有Arc，无每read receipt Box；所有已准入raw历史金额可保守保留到最后
实际Session/Inspection/Trace/failure owner，取消或readerready不自动refund。

当前只覆盖选定provider/future/sessionArc已知layout与初次openmanifest/HEADraw路径。
Registry BTree insertion/growth、canonicalPath/platform_data_root、preflight/catalog/session/journal/
recovery、JSONSerde/验证/clone、其他内部Head再读、opaqueStorageFuture/错误/OS/allocator heaps、
WebIndexedDBJS/Promise以及公开bareArc/Weak尾部仍Missing。Provider witness不是这些私有heap的总数。
所以基础接入不授完整512MiCPU/RSS或整个SourceLoader资格。SomeReadOnly不改变作品命令权威。

## 验证边界

CPU回归覆盖None作者身份/文件一致、同handle复用、旧None/foreign拒绝、已知callback锁外、
同步Future拒绝、manifestraw拒绝不改文件/registry、Head预算类别不是发布恢复，以及
WritableSome无callback/无写。端口自身验证原Head64Ki、manifest>64Ki允许、FD race与实capacity。
实际Native/Web调用与CLIknownsubset报告由组合根单独验收，编译不代替运行。
