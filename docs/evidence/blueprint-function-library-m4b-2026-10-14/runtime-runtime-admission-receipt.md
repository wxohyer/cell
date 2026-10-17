# M4B Runtime admission receipt

基线 `d5d42afd03b013364614c153cf96de14aa63f6fd`。本代理仅修改 runtime 源码、测试与 README；未提交。Core、Definition、Editor、SDK、App、Cargo/lock 均由各自 owner 负责。当前共享工作区并非 clean，其它 owner 的修改未回退。

## 实现

- 正式 Host 的 `authorize_library_type_closure(run, &LibraryTypeClosureCandidate)` 默认 typed Permission。Candidate 为完整 immutable source Arc + LibrarySpec Arc，不是权限；App 必须从真实冻结 catalog 验证完整 identity/publication/provenance/digest/layout。
- `freeze_library_types` 只在 Preparing、没有 Owner、一次调用；最多 64 source / 1 MiB weak directory/control。目录仅 Weak source/spec 与有限 TypeId proof。失效拒绝，不恢复 latest。安装在 generic prepared cache 查找之前检查完整 Program source/layout/payload/map，包括 type-only 无 callable 程序。
- 入值借用 Core allocation-free visitor/dryscan，接收 Program 的唯一 TypeTable 决定物理 canonical source；同内容独立 Arc 在不同 Program 合法，pointer 只检查规范后的实际 allocation。整批 drycost → Run retained/copy/temporary/projection credit → Core prepare/materialize。已 canonical owned map/value 原容器复用；owned exact String 移动，真实 borrowed String/map复制有信用。不存在 Runtime 第二 TypeTable/UUID注册权威/source ledger。
- 新 Prepared 先 Core preflight_cost 算 source/index/scratch，再 Run guard，prepare 后 guard贯穿 defaults/overrides规范到原子 cache+instance publish；cachedActual复用不重费。Core prepared source fee本 Program实际 allocations有界去重一次，跨 Prepared 共享同 Arc仍保守每 Prepared计费。
- 默认、变量、start、事件、Host/Library input/output、completion FIFO、普通/debug resume、public call/property/signal、Definition 包裹 Library 子值共享接收门。Handle/Resource/Bytes 仍原 owner/frozen resource 边界；public递归拒 Bytes。
- PublicEndpointLease 私有 immutable payload Arc+实际 Run guard。resolve可变Run先预算再完整signature/spec复制一次；aliases只share。validate_endpoint借正式export；只查询同步性时无堆borrowed view。Property输出规范到 caller table。lease所持 Source backing也本地actualArc去重保守计入guard，prepared活时可双算，避免Owner/prune后最后strong source漏费。Owner/Stop撤销逻辑访问，物理费用直到lastlease drop。Raw signature费用使用Core无堆capacity getter，binding plan/endpoint body克隆先credit。

## 实际验证

每条 Cargo 使用：

```
CARGO_HOME=/Volumes/App/codex/cell/blueprint-function-library/cargo-home
CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/build
TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m1a/tmp
```

- `cargo test --locked --offline -p cell_runtime --all-targets`：178 passed / 0 failed / 0 ignored；example仅编译、0 test。最终日志 `native-final-third.log`。
- `cargo test --locked --offline --target wasm32-unknown-unknown -p cell_runtime --lib -- --include-ignored`，使用实际 wasm-bindgen Chrome runner：26 passed / 0 failed / 0 ignored / 0 filtered。日志 `chrome-all-final.log` 明确 `Running headless tests in Chrome`；包括 M4B 9、M4A 5、Bytes 12。
- `cargo check --locked --offline --target wasm32-unknown-unknown -p cell_runtime --all-targets`：PASS，`wasm-final-second.log`。两个仅测试辅助方法在wasm test target未使用的 warnings，不影响production；这不是browser测试替代。
- `cargo fmt -p cell_runtime -- --check` 与 `git diff --check -- runtime`：PASS，`fmt-final.log` / `diff-check-final.log`。

Chrome环境：

```
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/wasm-cli/bin/wasm-bindgen-test-runner
CHROMEDRIVER=/Volumes/App/codex/Cell-raytrace-qa/rt5/browser-tools/chromedriver-mac-arm64/chromedriver
WASM_BINDGEN_USE_CHROME=1
WASM_BINDGEN_TEST_TIMEOUT=120
```

新增同源 9 项有意义回归覆盖默认 Permission、freeze once/beforeowner、坏布局/过期Weak/完整identity/source-map反例、两个 receiver table相等但独立Arc分别规范、20次变量更新不累计source费、tight copy峰拒且原变量保留、默认和Definition嵌套与实际Event、真实suspended HostTask/FIFO满重试/单次恢复、真实Library Property两Program返回规范、20lease aliases最后释放/Owner退休/拒绝时0signature clone，以及type-only ArrayMake真实VM执行/预算不足0prepared构建/cachehit一次。

保留修前/中间错误日志：`tests-second.log` 为共享Cargo.lock未更新时--locked拒；Root维护lock后通过。该次命令CARGO_TARGET_DIR曾写错为/Volumes/App/cell路径，但Cargo在lock检查阶段退出，检查确认该target不存在，无迁移生成物。`types-fifth.log` / `types-sixth.log` 分别记录测试fixture需要真实exact callable snapshot及callable contract semver；修fixture不放宽生产门。其余阶段编译占位日志保留，最终验收以以上final日志为准。

## 指纹与范围

`source-fingerprints.txt` 对runtime全部实际文件逐项SHA-256（包含未修改的Root example），`runtime-diff.patch`保留tracked改动，新增文件另在工作区与指纹表。本步骤没有修改根或其它owner文件。

未验证/不声称：Named SDK注册/标准guest profile（M4C）、真实Native/Web Named guest执行、Editor/Project正式导入保存重开、GUI视觉；当前Chrome验证是正式RunSession共同代码与可信catalog Host fixture，不是guest或GUI。App trusted catalog recompute/bootstrap与Editor type closure compiler由其它owner和Root组合验证。
