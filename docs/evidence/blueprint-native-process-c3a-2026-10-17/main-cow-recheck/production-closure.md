# Scalar 满槽测试 forward 的正常产品闭包等价证明

本次三个目标只静态forward，没有Cargo/UI执行或产品包改动。Main仅stage不commit；C3/DE独立
--only提交两个文件并保留旧映射。源修改范围和完整before/after/patch分别在main/c3/de子目录。

## 真实验证归属

C3b c3b-app-scalar-after-retirement-r02为12 passed/0 failed/0 ignored，exit0、source_equal=true，
总53.75秒，测试本身0.76秒；原始log SHA为41151402389d2725d578237e9fdee0acdff8a0586d743521a831bd454dd20f2d。
这是C3b已包含cfgtest清理的源码门，不是Main/C3/DE重新测试。冻结修前二进制的formal2与
HostProgress2各2/0属于原artifact，不列作cleanup验证。

新C3b原r01诊断明确Budget/cell.wasm.staging/native scalar retention slots are full，本地
新Host retained0/pending空，前项为填满八槽后未等真实回收的case；这才提供具体拒绝类别。
旧C3a r04缺少完整diagnostic的红、isolated1/0、scalar12 11/1、r05 38/0仍分列，不强行同因。

## 单次forward的严格边界

Native新增仅#[cfg(test)] getter。每树把这四行移除后，native.rs严格逐字节等于该树修改前；
原SCALAR_SLOTS增减逻辑、额度、Task/Host/worker协议、VM时钟与生产token都未改变。
完整tests.rs通过父模块的#[cfg(all(test, not(target_arch = "wasm32")))] mod tests引入，
整个文件在正常Native App、Bridge和Web产品构建时被排除。getter也仅cfgtest；未引入feature、
Cargo manifest或锁文件变动。测试只清理原满槽case自己的真实jobs，不减少断言或重试调用。

Main index对比确认只这两个授权条目变化；C3/DE commit也各只含两文件。其它既有staged/
worktree修改没有被覆盖或一并提交。静态rustfmt/scoped diff检查通过，尚无forward目标新运行门。

## 与Native v1实际构建观察的对比

读取center/logs/c3a-native-v1-automation-build.json（原exit0/source_equal=true），对其全部
9010个watch-after路径重新计算当前Main实际文件SHA-256，全部存在：

- 只有两个Rust路径变化：本次native.rs cfgtest getter和整个cfgtest tests.rs。
- 当前Native去除该getter后的SHA严格等于v1记录的7a3ea296c98b6b498e9f5f9b1f3479ad11e7949efb1f7aff5dcb45243d1fc6fe。
- 另外四条差异均为Markdown：App README、native-function-helper、native-process-profiles与
  function-library progress。全workspace没有对应变更Markdown basename的include_str!/
  include_bytes!引用；App较宽文本扫描只出现无关生成证据README文件名或docs/README菜单文案。
- 构建以后新增74个tracked路径全部在docs/evidence/blueprint-native-process-c3a-2026-10-17；
  没有新增Rust文件。其它被观察的Rust、Cargo manifests/lock、格式registry及assets全部SHA相等。

完整逐项差异、元数据SHA和规范边界在main-vs-native-v1-watch.json。这证明本次cfgtest
forward未造成正常产品代码/资源输入差异；无需仅因此重建既有v1 GUI产品。产品文件、helper
原件和签名未被本任务操作。此结论不把旧产品实际GUI证据重标为新cfgtest构建，也不声称
Main新测试已绿；Root仍应按新Main test源码运行相关门。

## 冻结目标

Main：HEAD35d85b7a，两个文件仅stage。
C3：fbf8a326b1524efa4e0111f0ccdeab5befd7b45e，父c29405cc。
DE：1ef0d62b1db4e959fa9602a421dca93bd6ab5d91，父24e9c2e6。
候选manifest仅append该增量，旧head/steps/patch和历史增量全部保留。Editor已获新heads及
Native/test cfg guard通知，后续sealed pin不能把这些新字节误配到旧HEAD。
