# M48 applied prepared digest GPU 回归范围

- 基线 `1411c161`。仅修改 `render/tests/pathtrace_refit.rs` 首个既有 actual GPU 测试，仍为4项 ignored。
- 新增初始上传未确认时 applied digest拒绝；上传完成后与base canonical digest一致。
- 同内容不同Arc静态owner资格拒绝；PreparedScene与Candidate跨owner组合拒绝。
- queued A及真实128B部分copy阶段：applied digest与静态recipe资格均拒绝，旧front不变。
- A确认后：getter、Candidate full-stream digest、同base M46 exclusive refit PreparedScene digest三者一致；静态recipe仍拒绝instance pose覆盖。
- 恢复base后：getter回到base digest，静态recipe资格恢复。覆盖Compact4/Extended8与32/64²4SPP。
- 既有MR前后组合加入canonical摘要不变检查：MR preview仍须由独立参数资格描述，canonical PreparedScene摘要不是最终material input hash。
- 空analytic/emissive light分支同样核对A/exclusive与恢复摘要资格；保持Extended `(payload0, allocation80)`，没有改固定光源上传期望。

仅执行该文件rustfmt和scoped diff --check。新增断言尚未编译或运行GPU，由主代理统一执行首项过滤验证。

限制：同设备位比较与digest资格不证明GPU字节完整读回、一般radiometric正确性、跨backend一致、Native UI或静态recipe实际保存重开。旧GPU成功日志不能替代本次新增断言的运行结果。完整摘要是显式全静态流扫描，测试没有性能收益声明。
