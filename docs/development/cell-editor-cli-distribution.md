# Cell Editor CLI 发行与安装合同（C7 本轮macOS限定范围完成）

当前macOS独立CLI已完成有界安装/迁移、源码受限作者保存冷开、真实helper正负例与
final payload managed update验收，最终author与runtime-render两包位于
`/Volumes/App/codex/Cell-editor-cli/c7/install-final/`。registry2244新包与旧a47的OS14/Recipe
分别保留真实来源；最终installed GUI attach与同Run交互/作者纯度/正常退出也已核。
本轮macOS限定交付范围验收完成，代码与文档按同一独立阶段提交交付；Linux/Windows、
Developer ID公证、Native pending-start Cancel、实际OIDN SDK与完整RSS等未验项见矩阵。
本次仅是在build与runtime_end零漂移之后更新文档，不改变旧binary、manifest或source receipt。

## 能力选择与固定布局

最终构建前以 `cargo metadata --locked --no-deps` 的实际 `cell_editor_cli.features` 为准。
脚本仅接受声明的CLI feature名，不允许任意dependency/Player profile字符串，显式项至多32。

| 选择 | 已落前序源码的含义；最终整合后复核 |
| --- | --- |
| 默认作者CLI | CLI default=[]，继续继承Editor默认memory-first作者能力与现有依赖；不是只读产品，也不是消除所有GUI传递依赖的精简build |
| `runtime` | 转Editor/headless-runtime；原连接运行控制和可选无窗口模型，当前声明logic/UI/Scene/显式函数，无GPU presentation或physical audio |
| `pathtrace` | 转原Saved Recipe inspect/render与原CancellationToken；独立于Player raster和作者Run |
| `oidn` | 含pathtrace并转原Editor OIDN feature；真实SDK及显式库仍是另外的运行门，不因feature编译自动可用 |
| `--no-default-features` | 只禁CLI自身默认feature；不推断它关闭Editor默认作者或全部传递依赖 |

默认发行仍带固定helper，manifest和实际包清单必须明确。脚本不重新发布GUI `.app` 或
独立Cell产品；GUI attach验收连接的是另行选择并核身份的既有GUI，不混入CLI包。

```text
macOS:  <installation>/bin/cell_editor_cli
        <installation>/Helpers/cell-function-runner
        <installation>/cell-editor-cli-deployment.json
Linux:  <installation>/bin/cell_editor_cli
        <installation>/libexec/cell-function-runner
        <installation>/cell-editor-cli-deployment.json
```

可迁移单位是整个目录，不能只复制bin丢helper。helper locator相对bin为
`../Helpers/cell-function-runner` 或 `../libexec/cell-function-runner`。原helper签名后摘要先
作为CELL_FUNCTION_HELPER_SHA256编入CLI，再原字节复制；CLI可单独签名，不能重新签
helper使pin失效。deployment manifest只记录交付身份，不授执行、不能替换编译pin。

## 当前脚本入口与构建来源

正式入口是 `scripts/package_cell_editor_cli.py`，配套纯测试为
`scripts/test_package_cell_editor_cli.py`。以下是可重复构建配方，不代表再次执行；实际构建须绑定
本轮实际 source-freeze、工具链与 feature 清单，不能以旧 prep 源或纯测试代替。

```sh
cd /Volumes/App/codex/Cell-editor-cli/c7/source
python3 scripts/package_cell_editor_cli.py \
  --output /Volumes/App/codex/Cell-editor-cli/c7/installed/CellEditorCLI \
  --target-dir /Volumes/App/codex/Cell-editor-cli/c7/build-cache --release \
  --features runtime
```

需要Recipe时可在该final metadata确有声明后显式加入pathtrace或oidn；`--offline`仅控制
构建依赖获取，不等于安装后离线运行已验收。脚本不跨OS构建；从rustc -Vv取得本机host，
同一CARGO_BUILD_TARGET用于helper和CLI，并从同host/profile目录取artifact。专用Cargo
缓存必须与输出目录互不包含，不能借构建缓存先修改旧安装。

脚本记录确切HEAD、dirty/status SHA，以及Git声明的tracked/untracked输入流式摘要，
含资源与可执行bit；symlink只记link声明、不越界展开。路径/计数/单文件/总字节有上限。
构建前后核同输入与原helper摘要；变化拒绝发布。这是来源绑定，不是权限/预算/执行批准。
C7环境/LFS/工具链和registry编译身份须从final源码重新记录，不能继承C5c数字。

macOS先调用现有helper builder，再复制已签helper与CLI。目录内CLI签名与真实codesign
校验必须有原日志。这里是**本机ad-hoc**，不是Developer ID、公证、App Sandbox或跨机器
Gatekeeper通过。Linux不套macOS签名；应在真实Linux本机另跑build/发布/运行门。
当前只读platform probe为Darwin arm64，已装targets只有aarch64-apple-darwin/wasm32；
Docker/Podman/Wine未发现，Linux/Windows实际运行未验证。Windows/其它OS当前脚本拒绝，
不加临时TCP/模拟helper绕行，也不据此声称整个Rust产品已支持Windows发行。

## 发布、更新与失败处理

默认output须全新目录，已有目录/leaf拒绝。只有显式 `--update` 才更新**本管理器完整、
未篡改**的旧安装。脚本先核128KiB以内的manifest、平台/manager/schema1、恰好两代码
文件及固定有限root/bin/helper目录项，再核大小/mode/hash与macOS签名；不递归扫描
外来目录。额外文件、symlink、缺件、坏hash/签名/元数据先拒绝，不把任意用户目录当包。

stage与lock位于同真实canonical parent。先复制/签名/验证、fsync代码与manifest，再用
目标OS排它创建或原子exchange发布；macOS沿现有rename_bundle，Linux要求renameat2，
不退化为两个rename的更新空窗。**这些是源码合同，纯测试不能证明实际OS原子性。**

| 情况 | 脚本实际区分的结果 |
| --- | --- |
| 发布前build/stage/签名/来源/旧树校验失败 | 不发布候选；旧安装的每个文件保持，需实际SHA和可运行证明 |
| OS调用抛错且无法证明输出未变 | 保留output/stage/lock供恢复；不能把异常当作未安装后盲重试 |
| 发布后验证/父目录sync失败，rollback成功 | 原子恢复旧安装并报告失败；须实际新旧manifest/hash与可运行性证明 |
| rollback失败 | 保留原output/stage/lock并明确恢复所需路径；不删可能承载旧安装的树 |
| 已安装但旧stage/lock清理失败 | 明确“已安装+清理失败”，保恢复路径，不冒称未发布或自动覆盖重试 |

manifest的files记录**交付后**CLI/hash及原helper/hash，source_binary_sha256记录签名前
artifact；两者不必相同。更新不等于项目保存、Run恢复、函数批准或清除helper隔离。

## 部署 manifest 的实际格式边界

固定文件 `cell-editor-cli-deployment.json` 由 `managed_by=cell.package_cell_editor_cli`
与整数 `schema_version=1` 识别，**没有 `schema_id` wire 字段**。`read_deployment_manifest`
按 UTF-8 JSON 对象读取，stat 与实际读取均限 128 KiB；每层重复键、非有限数、非法 UTF-8、
坏 JSON/过深结构均拒绝。`validate_install` 要求顶层及 helper-policy 的版本具有 Python
确切 `int` 类型且为 1，bool/float/指数形式的 1 不等价。未知顶层描述字段没有统一拒绝规则，
不能称整个 manifest 为 closed DTO。

`publish_install` 用 `json.dumps` 写出最终 manifest；`files` 只含恰好两项正规代码文件，
逐项比对 sha256/bytes/mode，不包含 manifest 自身。`helper_policy` 绑定固定相对路径及
交付 helper SHA，authority 明示 CLI 编译时 pin；它不授予函数执行权。source HEAD、dirty、
输入摘要/计数/字节、status、profile/features 和工具链字段记录来源，部分描述性字段
（source_root、package_version、source_binary_sha256 等）不是额外运行信任根。
锁目录的 `owner.json` 仅记录当前 pid/output，属于临时恢复线索，不是作者文档或执行许可。

[格式机器登记](../architecture/format-baseline-registry.json)以逻辑 ID
`cell.editor_cli_deployment`、`identity_mode=fixed_role` 和空 Rust type 登记此规范文件；
逻辑 ID 不会写入部署文件。检查器只对明确登记的 Python owner 与 `publish_install`
做 AST 字面量检查：真实 dict 中的 schema_version 必须恰好一次、值为确切 int1，排除
注释、字符串、bool/float、其它/嵌套函数与坏语法；没有通用 Python 自动发现或数据流证明。
reader/writer 的人工 codec 审计独立记录，不混入 Rust free Serde 扫描。新增后是 87 个 family /
89 个 Rust header，原 86/89 为继承基线；完整 JSON 拒绝与 OS 安装仍须执行回归。

## 已核安装范围与剩余门禁

真实C7验收至少包括从安装位置启动、整体迁移到新目录、cwd在包外、运行PATH不含
Cargo/rustc、源码不可用/受限时的来源访问证明、真实显式批准函数通过交付helper执行，
以及复制QA安装上的helper缺失/篡改/错误pin拒绝。改manifest不能授执行或修复编译pin。
只做--version、改cwd或删PATH不足以证明源码独立/真实helper可用。

必须保留旧包SHA对照，单列managed update成功与失败、回滚与清理；仅对task-owned QA
包做破坏性负例，不修改原项目/冻结源码/正在工作的GUI。GUI attach与首次承诺完整链路
的GUI leg已由最终installed CLI97e/2244连接App0af8/7d3实测：同Run一次物理click即时AX、
Pause/Resume/Stop、formal query/status/20文件纯度及原Popen81464 wait0，不能拿headless、
纯测试或已生成图片代替。逐项状态见
[C7证据记录](cell-editor-cli-c7-evidence.md)与[验收矩阵](cell-editor-cli-c7-acceptance.md)。


当前另有原Reply诊断投影窄修：旧a47安装窗口及OS14保持原身份，新source-build-diagnostic
候选已在最终安装包完成runtime诊断三负例与真实helper成功对照。部署脚本和Python checker没有改动，不能
把旧已安装包的通过或缺诊断raw换写为新candidate已验；详见[C7记录](cell-editor-cli-c7-evidence.md)。


最终2244窗口中，author默认包与[oidn,runtime]包的4代码SHA/4项ad-hoc签名已由Root重核；
迁移后包外cwd、无Cargo PATH、同deny profile的源码/cache catcontrols与正式Blueprint
prepare/apply/一次Save/冷开均通过。helper成功用实际交付文件与显式grant，三negative
(missing/tampered/wrong signed pin)保同Run typed诊断、脱敏与作者纯度；六原Popen全部0。
这不证明Stop当刻kill或尚未观察sequence的Native Cancel，也不是嵌套helper全sandbox。

Final managed-update-02用已签author→runtime-render payload，实际EXCL1/SWAP1、全部代码
字节/签名/source receipts及help0核验，stage/lock清理；不是semver升级或新build。01在
发布前遇QA TypeError，02仅修QA，原失败不抹。旧a47 OS14含QA注入fault的rollback/cleanup
分类保持旧payload窗口，旧Recipe inspect/render不改标为2244重跑。最终G0/G1另见
qa/installed-final-gui-01/root-final-gui-review.json；SDK、未验平台、公证、Native Pending Cancel
和完整RSS等进入后续milestone，保持未验；完整记录见[C7证据](cell-editor-cli-c7-evidence.md)与[矩阵](cell-editor-cli-c7-acceptance.md)。
