# M6A1 Definition错误捕获合同

基线 `784f2da83e0f7ed6e845f8b82021f088ea1ff118`，未提交，共享工作树和target。
源码五文件及原始日志SHA见manifest.json。

公开接口从blueprint_definition根reexport：

```rust
pub enum LibraryErrorMode { Propagate, CaptureBusiness }
impl LibraryErrorMode { pub fn is_propagate(&self) -> bool; }
pub fn library_error_port_id(key: &str) -> Result<PortId, DefinitionError>;
```

Default为Propagate。LibraryCallProperty.error_mode反序列化缺省Propagate，序列化
Propagate省略字段；严格字符串propagate/capture_business，未知/非字符串/null/
重复/额外字段拒绝。旧普通call的规范JSON逐字不变。

局部验证拒未选择的CaptureBusiness；必须取得实际合同后，node_signature与整份
Definition使用同一validate_error_mode判据，只对Compute Task且declared errors非空
接纳CaptureBusiness。Propagate的旧Function/no-error合同仍合法。

Capture签名保留exec/completed和全部真实库data PortId、顺序及现有PinId派生；
追加failed(Flow Output,port=None)，再追加code/message/field三个String Output，
id为各PortId.to_string，port=Some(PortId)。这三个输出属于作者调用模式，未进入
CallableSpec、LibrarySpec或精确callable摘要。

独立host namespace为526d78d4-5489-4d29-93a1-9a6edc194182，派生保留输入为
`cell.blueprint.library-call.v1\0error-output\0{key}`，仅三项精确key有效。

| key | PortId |
| --- | --- |
| code | bpport:ab0f58b1-20bb-537b-81cb-d6458685c310 |
| message | bpport:608daa73-fc36-5df9-997c-570c21c69b88 |
| field | bpport:39b1adb9-371e-51b1-9f58-7143b2f61854 |

签名生成显式检查保留ID与真实callable data ID冲突。private unit直接向同一生产guard
提供冲突PortId验证拒绝，不声称实际找到了UUIDv5碰撞；integration另核真实成功口
也叫code/message/field时身份仍与host错误口不同。

Root额外授权data.rs窄上限变更：仅LibraryCall CaptureBusiness可用518动态口，
普通模式和其它节点仍514，整个Definition/Graph ports预算未变。256inputs+256outputs
的最大合同从514追加4口可合法保存；519拒绝、Propagate使用518拒绝、较低总预算拒绝
均有回归。

Native全包117通过/0失败/0ignored（unit68、integration49，doctype0另外记）；
实际headless Chrome integration9与collision unit1均通过，后者16 filtered。
新增9项覆盖strict codec、未选择与非法合同拒绝、signature及identity、同名success口、
整Definition roundtrip/copy与最大边界；旧标量/作者值/数值成员黄金在全Native包内通过。

所有Cargo命令显式使用：

```sh
export CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home
export CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build
export TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp
cargo test --locked --offline -p blueprint_definition --test library_error_capture
cargo test --locked --offline -p blueprint_definition
export CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner
export CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver
export WASM_BINDGEN_USE_CHROME=1
export WASM_BINDGEN_TEST_TIMEOUT=120
cargo test --locked --offline --target wasm32-unknown-unknown -p blueprint_definition --test library_error_capture -- --include-ignored
cargo test --locked --offline --target wasm32-unknown-unknown -p blueprint_definition --lib reserved_error_outputs_reject_colliding_callable_port_identity -- --include-ignored
```

rustfmt --check与owned diff --check通过，没有升级工具链/依赖，没有修改Core、Editor、
Frontend、App或Cargo。外crate完整LibraryCallProperty literal由各owner补齐；本crate
仅一个旧完整literal补Propagate，其余使用Default。

尚未验证：Runtime Business分类/捕获、分支支配、异步竞争/取消、正式作者Command
及GUI新模式、产品Native/Web保存重开。这些由相应owner整合，不以Definition测试
通过宣称M6A整阶段完成。
