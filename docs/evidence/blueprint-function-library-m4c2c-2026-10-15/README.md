# M4C2C typed Task 桥接验收

日期2026-10-15，基线 `eec8446750eba9f7e92f9adf925d651a28d0b4fc`。
源码指纹与各原始日志路径、摘要见 [manifest](manifest.json) 与
[source-sha256](source-sha256.json)。生成物统一在
`/Volumes/App/codex/cell/blueprint-function-library/m4c2c`。

## 实现边界

Core纯投影只消费实际binding与TypeTable，不签发Source。完整tuple预检先于任何builder，
核对完整来源、Type/Field/Variant ID、numeric、Color/Vector及有限容量；错误不会构造前缀。
Runtime在原VM派发时捕获输入，只对真实悬挂ticket提供opaque permit。stage前核manifest
并预约copy/control费用，最终接纳仍核真实Program和批准来源，通过原FIFO交付。

App使用正式导入包/catalog、冻结实现、当前执行grant和相同FunctionTaskHost。Native
caller lease随queued Job、实际Store与输出保留，Store退出后才解析候选；Web沿原linked
validator/invokeTyped/Worker，取消等实际Promise退役后才退款。成功stage后背压保原结果，
不重派发算法；grant撤销丢弃成功，源proof过期也须让仍存活的原ticket受控失败。

## 执行证据

| 门 | 结果与范围 |
| --- | --- |
| Core all-targets | 204通过；projection专项Native8、实际Chrome同体8通过 |
| Runtime all-targets | 193通过；typed permit专项Native10、实际Chrome同体10通过 |
| WASM crate all-targets | 53通过；实际退出/输出Drop caller lease、ABI故障、旧scalar/buffer回归保持 |
| Native App | 实际`.cellfn→catalog→作者compiler→RunSession→App→Wasmtime→变量`链，完整结果、业务失败、背压、撤销、停止和预算回归见独立报告 |
| Web App backend | 实际Chrome2通过，生产linked validator、function-tasks.js与Worker执行真实guest；不是完整Web RunSession或GUI验收 |
| 旧App scalar / JS host | Native scalar9通过；App JS20通过；没有以typed测试替代原路径 |
| 编译 | workspace all-targets与App wasm all-targets通过 |
| 基础检查 | 锁定工具链与依赖；fmt、docs、环境实体化、格式登记及依赖边界检查日志分别保留 |

真实guest SHA256 `914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470`，
package SHA256 `568d513b9ea4ff8b2fef021a493bd4bd4df530ae2db955f618825447eafb79af`。
Native/Web使用同一guest字节。Record/List/Enum、f32与正零、Color/Vector、完整i64及声明
业务错误均走实际typed ABI，未用Host替代算法。实际Chrome日志包含运行地址与非零执行数。

独立回归和审查报告随manifest归档；各报告保留自身取样基线，后续Root修复及新增源过期
回归以最后日志为准。首次FIFO fixture尝试同时保留两个typed调用，被默认64MiB Run正确
拒绝；最终用正式空事件占FIFO验证单个结果重试，没有放宽额度。Native App短guest取消
没有观察到确定running停点；Native backend另以真实循环guest证明实际退出前lease保留。

## 后续门

compound默认值、parameter与未连线override仍在M4D；目前没有这些值的GUI作者入口。
本阶段没有执行typed Editor GUI、保存或冷重开，不将backend/Runtime专项称为产品验收。
完整App门保留M4A冻结1133通过/4失败/35跳过的历史错误，M5须完成具体诊断与最终复验。
默认64MiB Run只保证符合实际峰值预约的并发，不保证两个36MiB typed调用同时保留；
逻辑credit和lease证据不作操作系统RSS证明。
