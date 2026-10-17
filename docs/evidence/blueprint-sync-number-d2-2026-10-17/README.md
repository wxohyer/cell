# M6D2 Main 组件验证

基线为已接受 C4 的 `c3f5876d`，仅接入 D2 的29路径；原登记项保留，独立同步profile条目追加。没有提前接入E1/E2/D3或后续版本，未stage/commit。

Main实际Native组件 **16/0/0**：SDK4、IEEE1、宏1、正式证书4、原VM meter5、直接同步求值1。六组精确命令、来源、退出码、计数及对应无损raw日志见 [gates.json](gates.json)；共享 `cell_runtime` / 静态WASM包的 wasm32 lib检查exit0，包含新接口/SDK/Core，未编译EUI/App。

[source.json](source.json) 保留真实测试源摘要、基线与D2补丁身份；测试期间source/index/lock不变，之后只更新状态文档与此证据。[preflight.json](preflight.json) 保留无EUI依赖闭包及官方仅六个本地包dev-profile切源clean；不清第三方或旧release成本产物。首SDK -vv编译来源均为09ff Main。

本版是底层合同/SDK/证书/VM入口，没有新Native/Web引擎或Editor作者路由。Web仅静态编译，不能写成Chrome实际执行；既有双端GUI保留原[C4证据](../blueprint-native-resource-policy-c4-2026-10-17/README.md)，不称D2新GUI。正式同步Web/作者/保存重开由已批准D3/E3接续。新原包/派生预算边界见[合同](../../../blueprint_function_wasm/docs/sync-number-function-d2.md)。

格式门首次检出基线C3的三个nested Worker DTO登记遗漏；该Web文件与C4基线逐字相同，全部旧登记项保持。Root审阅后仅补host_request/number_request/animator_request三条128B、deny_unknown_fields、共享SDK解码的task-only内部边界，families为空、不新增持久格式或作者发布。原红及最窄复跑记录见checks.json。
