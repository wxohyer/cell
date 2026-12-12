# WASM Web task host

[`runner.js`](runner.js) exports `WasmTaskExecutor`; [`worker.js`](worker.js) is its trusted same-origin
Worker script. Neither depends on the editor, ProjectSession or Widgets. The composition root owns the
executor's scope and lifetime, and the Runtime controls Task resumption. Pausing a Run does not reset
an already running guest's deadline. This worker-based Task path is separate from
[synchronous Number Function reuse](../docs/web-instance-pool-e3.md).

The standalone `instance-baseline.html?plan=fixtures/scalar/plan.json` harness observes fresh Workers,
checks exact oracle bytes and preserves actual timing limits; it does not enable a pool. See the
[baseline contract](../docs/instance-baseline-e1.md) for staging and Native cross-checks.

The v1 runner accepts four Task profiles. The parent checks the validated descriptor before
compilation and sends its explicit profile on each invocation. The Worker rejects missing and
unknown profiles before instantiating a guest. The only cooperative Host operation is progress.

## Binary nodes and snapshot objects

On wasm32 with `web-backend`, [WebNodeTask](../src/unified_v2/web_executor.rs) accepts a
`ValidatedNodeV2Module`, entry index and `FrameValue` inputs. Call `WebNodeTask::start` after
checking the Run grant, await `task.result()` once, then recheck the grant before accepting the
`NodeCallOutcome`. Cancellation and Drop terminate the Worker and discard pending replies.
The [supervisor](node-task.js) uses the same-origin `cell-function-wasm/worker.js` deployed
by both applications. Each call compiles the validated bytes in a fresh Worker and instance.
Two calls may be outstanding per supervisor module, including replies awaiting acceptance.
Admission at capacity fails immediately. Preparation has 10 seconds. The 2-second execution
deadline starts before the execution permit and includes Rust response validation.

`cell.node.v2` uses ABI 2. Status zero carries either a complete tuple or a declared business
error. The Worker accepts no imports. The browser requires at most one table with an explicit
maximum of 4096 entries, up to 32 MiB of linear memory and 16 MiB per binary frame. Rust validates
the node contract, snapshot fields and event indices with the same SDK checks as Native.

For [real browser tests](../tests/unified_v2_web.rs), serve `worker.js` and `host-task.js` under
`cell-function-wasm/` and the sealed [Rust and C fixtures](../../examples/blueprint/object/)
as `rust.sealed.wasm` and `c.sealed.wasm` beside the test page. Run `unified_v2_web` with
ignored tests enabled. Use the browser's native Worker constructor for module scripts.

## Invocation contract

Initialize the generated wasm-bindgen module and pass its exports as `validator` to the constructor,
or use the asynchronous loader:

```javascript
import { WasmTaskExecutor } from "./runner.js";
const executor = await WasmTaskExecutor.create({
  validatorUrl: "./pkg/cell_blueprint_function_wasm.js",
});
const module = await executor.prepare(rawWasmBytes, approvedRawModuleSha256);
const controller = new AbortController();
const result = await executor.invoke(module, "lerp", {
  wire_version: 1,
  inputs: {
    a: { kind: "number", value: 10 },
    b: { kind: "number", value: 20 },
    t: { kind: "number", value: 0.25 },
  },
  parameters: {},
}, { signal: controller.signal });
executor.close();
```

`prepare` copies and validates raw bytes with Rust `ValidatedModule` before a compilation Worker
receives them. It checks the caller's approved `sha256:<lowercase hex>` against the actual raw module;
this SHA-256 identity gate runs before profile parsing, including for intentionally invalid fault
modules, and never strips the Cell custom section. Digest mismatch is a distinct
`identity_mismatch` host classification; substituted bytes cannot pass a vector that expects a
`validation` profile rejection. The opaque handle is bound to its executor and cache entry.
Callers cannot replace its frozen Rust contract, compiled module or dispatch entry. Evicted handles
return `unavailable`; prepare the original approved bytes again to obtain a current handle.
`isPrepared(handle)` is a read-only availability check. External handles retain only a cache token
and display metadata; keeping an evicted handle does not keep its compiled Module alive.

`invoke` validates the complete request using `cell_blueprint_function::wire::decode_request` before
admission. Inputs and parameters must already include all declared defaults. Raw UTF-8 bytes or a
JSON string are also accepted, including for malformed-input tests. `i64` is always a decimal string;
never convert its Wire `value` to a JavaScript Number. New Worker and instance memory are created for
every invocation. Instantiation runs without imports; version query, both allocations and invoke
share one cumulative guest deadline. No guest export runs on the UI thread.
Engine `RangeError` crossing an explicit guest export or instance boundary is reported as `trap`,
covering V8's guest stack exhaustion representation without matching error text. A host RangeError
outside those narrow boundaries retains its host classification.

The worker refreshes memory views after allocations and invocation, verifies non-null bounded
non-overlapping request/descriptor/response ranges, and copies at most 64 KiB into owned staging.
The main acceptance gate calls the same Rust strict response decoder as Native and re-encodes its
trusted complete result. Only a validated declared business error becomes
`{status:"business_error",wire:{wire_version:1,error:...}}`. It cannot select a host error kind.
Successful results are `{status:"ok",wire:{wire_version:1,outputs:...},module_digest,function_id,metrics}`.
Host rejection throws `WasmTaskError` with a fixed host-selected `kind`, `code` and bounded message.
Trusted Rust type/constraint diagnostics preserve their optional stable `field` key in that error
and `toJSON()`, allowing M2A to map the error back to an input/output Pin. Codes are at most 193
ASCII bytes, fields at most 64, and code/message/field together at most 4096 UTF-8 bytes; oversized
identities are rejected/omitted rather than shortened into another field. A decoded diagnostic's
own `kind` is never used to replace the host-selected classification.

## Bounded lifetime

The `scalar-probe-1` limits are exported as immutable `SCALAR_PROBE_LIMITS`:

- Guest wall clock: 2 seconds, owned entirely by the supervisor's `performance.now()` clock. The
  worker instantiates the profile-checked module and reports `ready` without calling any guest
  export. The supervisor fixes the deadline before sending one `go` permit; only then may the
  worker call version, allocations and invoke. Permit delivery, guest execution and result
  acceptance consume that same window. A delayed `started` notification never resets it.
  Worker-local timestamps are telemetry only, never compared with the Window's time origin.
  The host checks its deadline before and after response validation, seals one terminal result,
  then terminates the worker. This avoids false protocol failures from cross-realm clock offsets
  or independently coarsened timers while keeping the execution budget conservative.
- Timers and Worker messages remain subject to browser scheduling. Termination is best effort at
  the deadline; rejecting late results is an independent acceptance rule, not a claim of hard
  real-time scheduling or a browser-wide CPU/RSS cap.
- Module preparation deadline: 10 seconds from admission, including queue wait, compilation and
  acceptance. Dispatch never resets it; expired queued preparations are released without starting
  a compiler Worker. Compilation uses 1 active Worker and at most 4 queued preparations. Invocation
  uses 2 active Workers and at most 16 queued tasks, with a separate 10-second Worker instantiation
  window from dispatch before its cumulative two-second guest execution window.
- Request/response: 64 KiB each, JSON depth 8, scalar strings 32 KiB, error messages 4096 UTF-8 bytes.
  Guest module: 8 MiB; guest memory: maximum 512 pages / 32 MiB, checked by the shared profile.
- Aggregate accepted-response staging: 1 MiB. A response is never partially published. Request and
  response values are host-owned copies; guest pointers never become values in another invocation.
  This counter covers the executor's synchronous response copy/strict validation/acceptance phase.
  After the Promise resolves, returned values belong to the caller and no longer hold this permit;
  it is not a limit on all unconsumed Promise results or downstream runtime values. Native's
  `NativeOutput` keeps its staging permit until dropped, a stronger ownership rule. M2A must budget
  retained Web task results in the owning Runtime separately.
- Module cache: 8 modules and 32 MiB raw module bytes, LRU eviction only for entries with no queued
  or active calls. Queue admission pins the exact module/contract until one terminal result.
  Compiled code and the shared validator's own linear memory have separate browser allocation
  behavior; the raw cache byte count does not claim to bound their process RSS.
- Cancellation retires queued work without a Worker or terminates active work. All handlers check
  the closed job identity; duplicate/late completions cannot accept a second output. `close()` seals
  every outstanding task/preparation, releases queued pins and frees cached Rust wrappers.

The optional invocation `onStarted` callback exposes a frozen ID/digest, Worker-local start time
with its explicit clock domain, and the supervisor-local permit time. The
probe uses it to cancel a truly started guest. Production callers should normally use AbortSignal.
Limit overrides may only tighten queue sizes or deadlines; they cannot widen this profile.

## Real browser probe

Generate the real Rust guest, its direct Rust oracle and the negative fixtures using the
[shared probe recipe](../../examples/blueprint/wasm_functions/README.md). In a fresh staging directory,
serve these artifacts from the same HTTP(S) origin with the following layout:

```text
web/
  index.html
  probe-page.js
  runner.js
  worker.js
  pkg/cell_blueprint_function_wasm.js
  pkg/cell_blueprint_function_wasm_bg.wasm
  fixture/probe-vectors.json
  fixture/cell_function_wasm_fixture.wasm
  fixture/<fault modules>.wasm
```

Build `cell_blueprint_function_wasm` as a `wasm32-unknown-unknown` cdylib using the workspace's locked
toolchain, then run the matching wasm-bindgen CLI with `--target web --out-name
cell_blueprint_function_wasm` into `web/pkg`. Keep generated outputs in staging, not in the source tree.
The page uses `worker-src 'self'` and permits WASM compilation with `script-src 'self'
'wasm-unsafe-eval'`; it contains no inline script and fetches no remote runtime or CDN dependency.
An HTTP server is necessary; a `file:` load is not browser acceptance.

`probe-vectors.json` is schema 1. A minimal case envelope is:

```json
{
  "schema_version": 1,
  "source": { "head": "actual-source-commit", "expected_values": "direct-rust-run" },
  "module": "cell_function_wasm_fixture.wasm",
  "module_digest": "sha256:actual-raw-module-digest",
  "cases": [
    {
      "name": "identity-i64-max",
      "function_id": "identity_i64",
      "request": {
        "wire_version": 1,
        "inputs": { "value": { "kind": "integer", "value": "9223372036854775807" } },
        "parameters": {}
      },
      "expected": {
        "wire_version": 1,
        "outputs": { "result": { "kind": "integer", "value": "9223372036854775807" } }
      }
    }
  ],
  "fault_cases": []
}
```

This illustrates the envelope; function/port keys and expected values must come from the actual
guest contract and direct Rust execution. Each case may override `module` and `module_digest`, use
`request_text` to retain duplicate JSON keys. Direct Rust business vectors use
`expected_error:"<code>"` and `expected_error_wire:{wire_version:1,error:{code,message,field?}}`.
When the full envelope exists it is compared exactly, including message, optional field and key
set; code-only string and older `expected_error:{code,...}` vectors remain supported.
`expect_host_kind` checks a host rejection such as `validation`, `input`, `protocol`,
`identity_mismatch`, `trap`, `budget`, `timeout` or `cancelled`. A case's `cancel_after_ms` starts after the guest execution
start notification. Finite nonnegative `tolerance` optionally permits relative/absolute float
comparison; the default is exact. Integer strings and field key sets are always exact.

Optional `lifecycle:{module,module_digest,function_id,request}` names an independently generated,
statically valid infinite-loop guest. The browser then verifies wall-clock timeout, running cancel,
2 active / 16 queued / overflow rejection, queued cancellation and complete cleanup. No malicious
function is added to the standard product library. Native may classify its independent instruction
fuel limit before the wall deadline; reports retain that distinction.

Optional `performance:{case:"<successful case name>",iterations:50}` executes the same real guest
50 times using the cached compiled module and fresh Worker/instance per call. It retains every
phase sample, median/p95 and verifies every output against the same direct Rust result. Iterations
are bounded to 1–100. These timings do not measure browser process peak RSS; memory trends and
installation/transfer sizes require separate observations.

The page can fetch the fixture directory or read selected local `.json`/`.wasm` files; the generated
validator remains same-origin. `?autorun=1` starts after mount. The full result appears in the page,
`window.cellWasmProbeReport` and `cell-wasm-probe-complete` on `document`. Preserve the actual report,
browser version, raw digest, configuration and screenshot for each browser tested. A passing Node
test, successful WASM compilation or Chromium run does not assert Safari/Firefox acceptance.

## Host regressions

```bash
node --test blueprint_function_wasm/web/runner.test.mjs blueprint_function_wasm/web/worker.test.mjs
```

These tests use controlled Worker/validator doubles and real WebAssembly.Memory objects to cover
queue/cancel races, delayed start clocks, duplicate messages, pinning/eviction, staging and ABI range
checks including `memory.grow`. They do not substitute for the real shared-Rust validator and actual
Rust guest in a browser. The production bridge/worker is unchanged by these doubles.

## Buffer Task transport

`cell.buffer.v1` uses the same executor lifecycle, sealed module identity and
Rust contract validator with independent finite `BUFFER_TASK_LIMITS`. Scalar
`invoke` remains confined to `cell.scalar.v1`. The independent entry is:

```javascript
const result = await executor.invokeBuffer(handle, functionId, control,
  [{slot: 1, bytes: inputUint8Array}], {signal, onStarted});
try {
  // All tuple members/control metadata have passed the shared Rust validator.
  const buffer = result.buffers[0];
  const logicalBytes = new Uint8Array(buffer.bytes, 0, buffer.length);
  // Consume/copy while the caller's output transport capacity credit is held.
} finally {
  result.releaseBuffers(); // transfer(0), verify original ArrayBuffers detached
}
```

Returned `buffers` contain `{slot, bytes: ArrayBuffer, length}`. `bytes.byteLength`
is the allocated capacity, while `length` is the verified logical extent. The
host charges capacity until `releaseBuffers()` explicitly detaches every original
allocation; it never treats dropping a JS reference as synchronous physical free.
The profile requires `ArrayBuffer.prototype.transfer`. Worker termination occurs
before Rust response validation and Promise acceptance. Queued input copies and
unaccepted output transports are explicitly disposed on cancellation/failure.
`outputTransportBytes` counts accepted capacity until disposal, independently of
transient control `stagingBytes`.

Rust request/response validators inspect actual buffer extents and share the
SDK's strict control/length validators. Payload bytes never enter control JSON or
a second validator WASM copy. The Worker implements only eight finite imports;
it never compresses/decompresses on the host, and only sealed owned output slots
can appear in a successful complete tuple. Error control discards partial outputs
without publishing them. Per-call slot integers have no Runtime authority.

`runBufferProbe` consumes a schema 1 plan with `profile: "cell.buffer.v1"`, shared
`module`/`module_digest`, bounded `cases`, raw `inputs:[{slot,path}]`, strict
`request` control, `expected` response control and `output_sha256` keyed by output
port. Business errors use `expected_error_wire`; host rejection cases use
`expect_host_kind`. Optional `fault_cases` and `lifecycle` use independently sealed
malicious guests, with actual wall timeout, running cancellation and queue cleanup.
`tests/buffer_web.rs` requires the explicitly built HTTP probe and executes it in
real Chrome; Node doubles only verify host edge cases.

Buffer ABI keeps status 0 success, 1 declared business error and 2 protocol/system
refusal. A host-observed capacity, processing or import-count violation is a
`budget` failure. When the SDK refuses locally before a host import and returns
2 without completion control, the host reports `protocol`; it does not infer a
host budget event from untrusted guest status. Those cases still accept no
outputs and terminate the actual Worker. Wall timeout is independently owned by
the supervisor. The shared probe records these distinctions explicitly.

`invokeBuffer` also accepts `outputCapacity` in its options. It must be a safe
integer from 0 through 16 MiB and only tightens allocation before the guest runs.
The admitted value is the lesser of the requested capacity and the frozen
contract's total Bytes output bounds (each unconstrained Bytes port uses 8 MiB,
with a 16 MiB call maximum). When omitted, that contract total is used; a callable
with only scalar outputs reserves zero output capacity. Zero is a caller credit
overlay, while SDK `BufferLimits` still requires its own limits to be positive.
The Worker checks aggregate `output_create` capacity before allocation, and the
supervisor verifies returned logical extents and allocated capacity against the
admitted value. Negative, fractional, nonfinite or oversized options fail before
admission; options cannot mutate the SDK/global limits.

The executor independently owns finite transport credits, separate from the
App/Runtime's Run ledger: aggregate input copies and output reservations are each
limited to 32 MiB. Admission reserves the actual input-copy size and the entire
call output capacity before creating copies or a Worker. Queued calls retain those
credits. Accepted results retain only their actual allocated capacity; unused
credit refunds on completion, input credit refunds after actual Worker termination
or queued-copy disposal, and output capacity refunds only after explicit detach.
Held outputs therefore prevent further admissions at 32 MiB until consumed.
`inputTransportBytes` and `outputReservedBytes` expose pending credits;
`outputTransportBytes` exposes accepted allocated capacity. No additional
resident Bytes store or Runtime authority is created. Root-level Run credits may
be stricter and must still be reserved by the App before dispatch.

Input capacity uses captured TypedArray/ArrayBuffer intrinsic getters, followed
by plain normalized views shared between Rust preflight and the actual clone.
Caller subclasses, own `length`/`byteLength`/`buffer` properties and proxies cannot
underreport a copy reservation. The public Rust bridge independently reads actual
intrinsic extents. The same intrinsic normalization protects bounded control and
module copies before allocation.

## Typed Task

`invokeTyped(handle, functionId, request, options)` 是显式 `cell.typed.v1` 入口。它使用冻结
Rust `validate_typed_request/response`，沿同一排队、缓存、Worker 许可、取消与截止路径。
Worker 中无 imports，仍用 `cell_abi_version/cell_alloc/cell_invoke`；请求/响应独立限制 1 MiB，
scalar 的 64 KiB 门不扩大。integer 保留十进制字符串，名义候选只携带源内稳定 IDs，
不接受 Runtime Source 或执行授权。完整 tuple 与已声明业务错误在共享 SDK 接纳后才发布。

受控 Worker 返回后先 terminate，再进入 Rust typed response 校验。JSON 分配预算为
16 MiB；主控在复制前按 SDK 定义预约固定 36 MiB（JSON、DTO、原始消息和 scratch），
累计 transient typed staging 为 64 MiB。所有失败路径在 finally 归还费用，statistics 的
`typedStagingBytes` 应回到零。Promise 后 JS 返回值属于调用方，须由 App/Runtime 独立计费；
这与 NativeTypedOutput 持有 host staging 直到 drop 的规则不同。浏览器调度与 RSS 限制
继续采用上述边界，不能把 terminate 请求说成硬实时调度。

`runProbe` 通过 plan 的显式 `profile: "cell.typed.v1"` 选择该入口，记录同一真实 module digest
和 typed 限制。实际 Chrome 门使用 `tests/typed_web.rs` 的 `--include-ignored`，服务需与
测试 iframe 的 COEP 配置一致，report postMessage 必须定向到实际 parent origin。

## Cooperative Host Task

新增 `invokeHost` 显式处理 `cell.host.task.v1` 的真实诊断进度。Worker 在 status2 返回事件
循环，父 Rust `WebHostSession` 核验并等待原安全点 async ACK 后恢复同一实例；无同步父调用、
SharedArrayBuffer 或新增 COOP/COEP 前置。
完整 API、原截止/取消与真实 SDK browser probe 在
[受控进度 Host Task](../docs/controlled-host-task.md)。`host-probe.html` 消费同字节真实
SDK guest、直接 Rust oracle 和独立故障模块，Node doubles 不代替实际 Chrome 验收。
