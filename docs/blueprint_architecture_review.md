# 蓝图模块全面架构审查报告

- **审查范围**：`blueprint`、`blueprint_function`、`blueprint_function_wasm`、`editor/blueprint`、`editor/blueprint_compiler`、`frontend/blueprint`（共 6 个 crate）
- **仓库分支 / 提交**：`fx1` (`b99636e81`)
- **审查日期**：2026-12-12
- **统计口径**：所有 panic、安全与防御性指标均严格剔除 `tests/`、`*_tests.rs`、`tests.rs` 及 `#[cfg(test)]` 模块，仅统计生产代码。

---

## 1. 跨模块体量与风险总览

总计 **447 个 `.rs` 文件 / 245,359 总 LOC**（生产代码 **170,226 LOC**，测试代码 **75,133 LOC**）。

| Crate | 文件数 (生产/测试) | 生产 LOC | 测试 LOC | 生产 `.unwrap()` / `.expect()` | 生产 `panic!` / `unreachable!` | `unsafe` | `#[allow]` | `Rc<RefCell>` / `.borrow_mut()` | God 文件 (≥1500 生产行) |
| :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `blueprint` | 57 (36/21) | 18,070 | 15,675 | 14 / 53 | 0 / 9 | 0 | 1 | 0 / 0 | 0 |
| `blueprint_function` | 26 (26/0) | 11,666 | 393 | 42 / 11 | **17** / 9 | 12 | 0 | 2 / 32 | 0 |
| `blueprint_function_wasm` | 29 (27/2) | 11,102 | 2,340 | 73 / 15 | 0 / 0 | 16 | 5 | 3 / 2 | 0 |
| `editor/blueprint` | **210** (164/46) | **89,179** | 26,502 | **218 / 210** | 0 / **24** | 0 | **13** | 0 / 3 | **9** |
| `editor/blueprint_compiler` | 10 (8/2) | 3,856 | 1,896 | 2 / 0 | 0 / 1 | 0 | 0 | 0 / 0 | 1 |
| `frontend/blueprint` | 115 (78/37) | 36,513 | 28,167 | **144 / 85** | 0 / 8 | 0 | 6 | **17 / 224** | **3** |

---

## 2. P0 — 系统性架构问题与正确性/崩溃风险

### P0-1：`editor/blueprint` 过度防御成灾——用 1.2 万行生产代码手工精算“字节级预报价”

- **量化事实**：`editor/blueprint/src/incremental_adapter/` 独占 **104 个文件、60,237 LOC**，是整个蓝图体系最大的复杂度黑洞。其中 `*_budget`、`cost_math`、`query_cost`、`opening_shape`、`host_quotes` 等预算/预报价子系统包含 **33 个生产文件、12,275 生产 LOC**（含配套预算测试接近 **20,000 LOC**）。
- **代表文件**：
  - `editor/blueprint/src/incremental_adapter/node_budget/node_delete_budget.rs`（1,696 生产 LOC）
  - `editor/blueprint/src/incremental_adapter/definition_declaration_budget.rs`（1,632 生产 LOC）
  - `editor/blueprint/src/incremental_adapter/signature_cache_budget.rs`（1,563 生产 LOC）
  - `editor/blueprint/src/graph_actions/sequence_budget.rs`（1,228 生产 LOC）
- **问题本质**：为了在执行编辑命令前预算出精确的 `work_units`、`staged_bytes`、`resident_bytes` 上界，代码到处手写 `size_of::<T>()`、递归估算 `SemanticValue` 树深度和 `BTreeMap` 字节开销，甚至在 `create_profiles.rs:293-295`、`property_scope_budget.rs:88`、`signature_cache_budget.rs:456` 专门用 `#[allow(dead_code)]` 保留“仅用于 `size_of` 布局 Bound 或证明形状”的幽灵字段。每改动一个数据结构字段都必须同步修改对应的 budget 算式，维护成本远超它防住的 OOM/DoS 风险，而且与执行热路径的大量裸 `.unwrap()` 形成严重反差（见 P0-4）。

### P0-2：`blueprint_function` 底层通用 crate 硬编码上层业务能力 + 17 处生产 `panic!` + 极低测试覆盖

- **分层越界**：`blueprint_function` 本应是领域无关的函数协议与执行抽象，但 `blueprint_function/src/task.rs`（L244、L254、L265、L275、L623-624、L812、L826）直接硬编码了 `"ui.public_property.read"`、`"ui.public_property.write"`、`"animator.get_phase"`、`"animator.seek"`，并通过字符串切片相等判断跳过能力校验：
  ```rust
  self.spec.as_ref().unwrap().capabilities == ["ui.public_property.read"]
      || self.spec.as_ref().unwrap().capabilities == ["animator.get_phase"]
  ```
- **崩溃风险与测试倒挂**：整个 crate **11,666 行生产代码仅有 393 行测试代码**（测试占比 3.3%），却是 6 个 crate 中唯一在生产代码里大量使用 `panic!()` 的模块（**17 处**，集中在 `guest/raw.rs` 9 处、`typed/raw.rs` 7 处，`native.rs:860` 还保留 `panic!("legacy typed metadata reached business body")`）。外部输入或版本错配的 schema/metadata 一旦进入这些分支将直接击穿宿主进程。

### P0-3：`frontend/blueprint` 高度依赖 `Rc<RefCell<State>>` 重入风险与 229 处生产 `.unwrap()`/`.expect()`

- **共享可变状态重入隐患**：`frontend/blueprint/src/blueprint_surface.rs:242` 的 `State` 高达 **28 个字段**（内部再套 10 个子 State），全 crate 分布 **17 处 `Rc<RefCell<...>>`** 和 **224 次 `.borrow_mut()`**。高频热点：
  - `frontend/blueprint/src/blueprint_surface/widget_impl.rs`（66 次借用：19 `borrow_mut` + 47 `borrow`）
  - `frontend/blueprint/src/blueprint_views/navigation_and_actions.rs`（47 次借用：25 `borrow_mut` + 22 `borrow`）
  - `frontend/blueprint/src/blueprint_organization_canvas.rs`（47 次借用：22 `borrow_mut` + 25 `borrow`）
  - 任何事件分发、异步回执或绘制回调一旦在持有 `RefMut` 期间触发重入，即刻触发 `BorrowMutError` panic。
- **生产 `.unwrap()` 热点**（144 `.unwrap()` + 85 `.expect()`）：
  - `frontend/blueprint/src/slot_inspector.rs:808, 822, 852, 904` 连续出现双 `.unwrap()`（`*at_mut(self.draft.as_mut().unwrap(), &self.paths[self.path].parts).unwrap()`）；
  - `frontend/blueprint/src/debugger.rs:285-295` 对树节点和 `downcast_mut::<ScrollView>()` 直接 `.unwrap()`；
  - `self.template.id(...).unwrap()` 遍布 `slot_inspector.rs`、`author_members/` 和 `inspector/`，UI 模板字段一旦改名即为运行时崩溃。

### P0-4：`editor/blueprint` 生产热路径存在 428 处 `.unwrap()`/`.expect()`，防御重心严重失衡

- 一边花费 1.2 万行代码做字段级溢出与预算预检，一边在真正落盘/生成 diff 的热路径密集使用裸 `.unwrap()`：
  - `editor/blueprint/src/incremental_adapter/node_delete/apply_and_diffs.rs` 单文件 **25 处生产 `.unwrap()`**（包括 L299 `next.base.environment.as_ref().unwrap()`、L352/L640 `groups.get(&graph).unwrap()`、L764-765 `node_tables.get(&graph).unwrap()`、L872-873 `wires.as_ref().unwrap()` 以及十余处 `serde_json::to_string(...).unwrap()`）；
  - `editor/blueprint/src/extraction.rs`（16 处）、`library_project_adapter.rs`（15 处）、`attachment_authoring.rs`（15 处）、`definition_declaration_store.rs`（14 处 `.expect()`）、`behavior/content_mutations.rs`（13 处）。
- 增量状态机一旦出现局部不一致，系统会直接 panic 而非返回受控的 `ProjectCommandError`。

---

## 3. P1 — 冗余设计、God 文件与可维护性瓶颈

### P1-1：13 个生产 God 文件（≥1,500 LOC）与超长函数

| 生产 LOC (总 LOC) | 文件路径 | 核心问题 |
| :---: | :--- | :--- |
| 2,497 (3,159) | `frontend/blueprint/src/blueprint_paint.rs` | 107 个顶层/impl 项，5 处 `too_many_arguments`，混杂节点卡片、接口边界、引脚发光、磁吸连线、调试流光与标签绘制 |
| 2,184 (2,184) | `editor/blueprint_compiler/src/program_compiler.rs` | 单文件承担全编译管线，`stage2_lower_graphs` (~490 行)、`stage1_resolve_declarations` (~299 行)、`lower` (~262 行)、`stage3_register_entries_and_public_interfaces` (~214 行) 高度耦合 |
| 1,890 (1,893) | `editor/blueprint/src/project_adapter.rs` | 巨型项目适配门面 |
| 1,886 (1,889) | `frontend/blueprint/src/blueprint_organization_canvas.rs` | 组织画布交互、布局、状态变更高度耦合 |
| 1,872 (1,872) | `editor/blueprint/src/incremental_adapter/definition_declarations.rs` | 声明增量逻辑臃肿 |
| 1,789 (1,789) | `frontend/blueprint/src/blueprint_surface/widget_impl.rs` | 承载 66 次 `RefCell` 借用，混杂输入、菜单、滚动、动画与布局 |
| 1,696 (1,761) | `editor/blueprint/src/incremental_adapter/node_budget/node_delete_budget.rs` | 删除预报价巨型文件 |
| 1,678 (1,678) | `editor/blueprint/src/incremental_adapter/current_members.rs` | 成员状态维护过重 |
| 1,663 (1,779) | `editor/blueprint/src/incremental_adapter/wire_patch.rs` | 连线增量补丁过长 |
| 1,632 (1,679) | `editor/blueprint/src/public_interface.rs` | 公共接口投影逻辑集中 |
| 1,632 (1,632) | `editor/blueprint/src/incremental_adapter/definition_declaration_budget.rs` | 声明预报价巨型文件 |
| 1,627 (1,627) | `editor/blueprint/src/incremental_adapter/definition_declaration_store.rs` | 声明存储与 diff 逻辑过重 |
| 1,619 (1,619) | `editor/blueprint/src/action_schema_source/behavior_ops.rs` | 行为操作 schema 过于集中 |
| 1,507 (1,507) | `editor/blueprint/src/document_pages.rs` | 文档分页逻辑过重 |

### P1-2：`blueprint_function` / `blueprint_function_wasm` 多代协议并存与冗余分层

- `blueprint_function` 同时维护多套编解码与执行路径：`wire.rs`（502）+ `buffer/wire.rs`（732）+ `typed/wire.rs`（711），以及 `native.rs`（1,060）+ `node_v2.rs`（1,017）+ `guest/raw.rs`（911）+ `typed/raw.rs`（1,284）。`native.rs:860` 的 `legacy typed metadata` 残骸表明 v1/v2 迁移尚未收口，新旧契约长期双轨维护。
- `blueprint_function_wasm` 同时铺开 `native.rs`（1,427）、`controlled_native.rs`（211）、`unified_v2.rs`（1,288）、`process/mod.rs`（1,474）、`sync_policy.rs`（1,051）、`sync_reuse.rs`（610）、`sync_web_pool.rs`（602），同步执行策略被过度切片，且已出现明显死代码堆积。

### P1-3：12 个生产结构体严重膨胀（≥20 字段）

- **运行时核心**：
  - `Frame`（**30 字段**，`blueprint/src/invocation.rs`）
  - `CompiledProgram`（**28 字段**，`blueprint/src/program.rs`）
  - `ProgramInvocation`（22 字段，`blueprint/src/invocation.rs`）
- **前端状态**：
  - `State`（**28 字段**，`frontend/blueprint/src/blueprint_surface.rs`）
  - `DebugInspectionModel`（26 字段，`frontend/blueprint/src/debugger_inspection.rs`）
  - `TimelinePanelState`（21 字段，`frontend/blueprint/src/timeline_panel/state.rs`）
- **编辑器增量层**：
  - `SignatureMetrics`（25 字段，`editor/blueprint/src/incremental_adapter/signature_metrics.rs`）
  - `Shape`（25 字段，`editor/blueprint/src/incremental_adapter/node_budget/node_delete_budget.rs`）
  - `Shape`（22 字段，`editor/blueprint/src/incremental_adapter/node_budget/opening_shape.rs`）
  - `DecodedSignatureCounts`（20 字段，`editor/blueprint/src/incremental_adapter/signature_cache_budget.rs`）
  - `NodeIndexes`（20 字段，`editor/blueprint/src/incremental_adapter/node_insert.rs`）
  - `Working`（20 字段，`editor/blueprint/src/incremental_adapter.rs`）

### P1-4：前端依赖穿透、防御性噪声与样板重复

- **依赖穿透**：`frontend/blueprint/Cargo.toml` 同时直接依赖 `db`、`cell_project`、`cell_semantics`、`wgpu`、`render`，视图层既穿透编辑器抽象直接操作底层存储/语义协议，又直接编写 GPU 渲染管线。
- **防御性噪声**：`frontend/blueprint` 中存在 **79 处 `.is_finite()`** 和 **95 处 `.clamp()`** 散落在绘制、命中检测和特效计算中，大量是对内部受控标量反复防御，而非在输入边界（缩放、拖拽、反序列化）做一次性归一化。
- **样板重复**：`frontend/blueprint/src/member_variables.rs`（1,321 生产 LOC）与 `frontend/blueprint/src/member_functions.rs`（1,236 生产 LOC）在列表渲染、重命名、选中同步与表单交互上高度对称，存在大量复制演化逻辑。

---

## 4. P2 — 局部代码卫生与编译债务

- **25 处生产级 `#[allow(...)]`**：
  - **19 处**为 `#[allow(clippy::too_many_arguments)]`（`blueprint_paint.rs` 5 处、`blueprint_function_wasm` 5 处、`editor/blueprint` 7 处、`view_canvas_paint.rs` 1 处、`timeline_panel/paint.rs` 1 处），反映出核心绘制/构造接口缺少参数上下文结构体；
  - **5 处**为 `#[allow(dead_code)]`，全部位于 `editor/blueprint`（多数用于保留预算估算的幽灵布局结构体）；
  - **1 处**为 `#[allow(unused_imports)]`（`blueprint/src/invocation.rs:321`）。
- **8 处活跃编译期死代码警告**：位于 `blueprint_function_wasm/src/controlled_host.rs`（`Session`）与 `blueprint_function_wasm/src/sync_execution.rs`（`MAX_FUEL`、`business_error`、`Cancellation`、`CancellationClaim`、`Ledger::annotate`）。
- **非常规模块映射**：`editor/blueprint/src/incremental_adapter.rs` 大量通过 `#[path = "..."]` 手工挂载零散文件，打破 Rust 标准目录约定，提高导航与重构成本。

---

## 5. 建议重构落地顺序（低风险优先）

1. **止血与解耦（低风险）**
   - 清理 `blueprint_function_wasm` 的 8 处 dead-code 编译警告；
   - 将 `blueprint_function/src/task.rs` 中 `"ui.public_property.*"` 与 `"animator.*"` 的硬编码改为由上层注入 capability 策略 trait；
   - 为 `blueprint_function/src/guest/raw.rs` 和 `typed/raw.rs` 补齐异常输入单元测试，把 17 处 `panic!()` 收敛为 `Result`。
2. **拆分最高频改动的 3 个 God 文件（低风险）**
   - 拆分 `frontend/blueprint/src/blueprint_paint.rs`（节点卡片 / 连线几何 / 调试特效 / 接口边界）；
   - 拆分 `editor/blueprint_compiler/src/program_compiler.rs`（按 stage1/2/3 与校验拆子模块）；
   - 拆分 `frontend/blueprint/src/blueprint_surface/widget_impl.rs`，并引入上下文参数结构体消除 19 处 `too_many_arguments`。
3. **收敛生产崩溃点与 `RefCell` 借用面（中风险）**
   - 消除 `slot_inspector.rs`、`debugger.rs`、`apply_and_diffs.rs` 中的热点 `.unwrap()`，改为显式错误返回或强类型控件句柄；
   - 对 `frontend/blueprint` 的 `Rc<RefCell<State>>` 推行“只读快照 + 命令队列”模式，确保事件回调绝不在持有 `RefMut` 时触发外部 widget 调用。
4. **架构级减负（高收益）**
   - 重新评估 `editor/blueprint` 的 1.2 万行 `*_budget` 体系：若业务仅需防范异常大文档，将其降级为按节点数/总字节数的粗粒度 $O(1)$ 护栏，移除字段级 `size_of` 精算与幽灵布局结构体；
   - 排期下线 `blueprint_function` / `blueprint_function_wasm` 中的 v1 legacy 协议路径，统一到单轨实现。
