# V06a2.1 Project接线交接

基线f33f4c28；只修改store/registry/open/publication/managed与内嵌tests，
一份project/docs/managed-read-admission.md。Source镜像/逐SHA/patch在project-source-proof-01/proof.json。

## 稳定API与正式入口

DesktopProvider new_with_read_admission在knownSelf+inlineRegistry控制构造前callback。
新增trait open_project_with_read_admission返回同步Result再Future，None委托原open，
Some仅ReadOnly且实际matchingCtorhandle。future先inline构建，用actualsizeof_val+Boxhandle
已知layout准入，再Boxpin；同步失败不造未准入errorFuture。
Registry/open沿唯一旧authority，SomeSession必须actualsamehandle，旧None/foreign不retroclaim；
候选输掉先释放Registry锁。Scope字段last，实际Sessionlaststrong以前保活同port。
Root DB callback接原topology/serde/validate，Manifest没有新增64Ki门。
ScopedpreflightPublisher Head64Ki在knownraw分配前检查，但通过原Storage/security/context读取；
不原生fd旁路Storage拒symlink规则。Desktop directmanifest/beforeHead/revalidate用port finitefd helper。

## 失败分类

数值quota/overflow直接ProjectReadAdmissionError，Publisher透ProjectCommitError::ReadAdmission，
DesktopnestedSessionCommit精确Budget/Unsupported，不Recovery/Storagebudget0。
Head原InputCap64Ki坏数据保持原RecoveryRequired格式/policy类别，原None不移动cap。

## 实测CPU与final日志

project-lib-tests-final-01.log：186passed/0failed/0ignored，生产源已含最终InputCap区别。
project-admitted-tests-final-02.log：5passed，完整lib后仅增强现有第一测试的actualSessionportlastowner
断言，生产源不变。同步Future/manifestquota拒绝、Headbudget不Recovery、文件/registry不变、
真实samehandle复用、旧None/foreign不retag、knowncallbacktryRegistrylock、WritableSome无callback/write
和None作者身份/版本/文件对照全部通过。最初portCPU enum缺项compilefail原log仍在，Root补明确映射。
fmt/diffcheck通过，所有Cargo窗口已释放；不GPU、不提交。

## Remaining

Callback已在Registry/Session锁外；但Provider控制witness不含RegistryBTree节点增长、canonicalPath/
platformdataRoot/未知后台heap。JSON/catalog/session/journal/recovery/其他内部Head、OpaqueStorageFuture/
错误/OS/allocator、WebJS/async尾部以及bareArc/Weak生命周期仍Missing。
没有第二Project账本/规则或提高512Mi门。本版基础只统计selectedknownlayout。
Root负责全调用方/wasm/featureoff、实际Native及原GPU门、文档和提交。
