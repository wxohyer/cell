# C7 发行验收矩阵（Native/OS实测与未验限制）

当前矩阵按真实证据区分窗口：旧a47包的OS14与Recipe保留原身份；最终2244包已完成
安装复核、受影响Native正负例和final payload managed update；最终installed GUI的G0/G1
已核同Run交互/暂停恢复停止、作者纯度/20文件与原wait0。本轮macOS限定范围验收完成，
代码与文档按同一独立阶段提交交付；未验平台/SDK等另列。pure17仅编排double，
不与OS/Native执行相加成独立总数。

| ID | case/约束 | 真实验收所需证明 | 当前状态 |
| --- | --- | --- | --- |
| P0 | actual final-source/features | 默认author与runtime/pathtrace/oidn以final metadata核；CLI default=[]不误称关闭Editor默认；unknown/dependency profile拒绝 | 通过：final author=[]、runtime-render=[oidn,runtime]及声明表hash已核；不是关闭Editor默认 |
| P1 | source/registry冻结 | tracked+untracked文件内容/路径/type/mode、HEAD/status/lock/toolchain/registry编译身份构建前后相同 | 通过原构建/QA窗口：full10934到runtime_end零漂移；本次仅后续10MD prose delta |
| P2 | Native target/profile一致 | rustc host用于helper+CLI，同target/host/profile取件；缓存不包含安装目录，不能构建先写旧包 | 通过本机aarch64-apple-darwin/debug/同host helper与CLI；不宣称跨编译 |
| P3 | helper-first pin | 真实helper先签名/摘要再编CLI；复制/CLI签名后helper原字节SHA不变；manifest不改pin | 通过：helper-first签名/编译pin来源，final真实helper成功及有效签名错pin拒绝 |
| P4 | 新安装固定树 | 新root/bin/helper/manifest恰好预期正规非setid文件；签名/尺寸/hash/mode与交付清单一致 | 通过：两final固定树/manifest/4代码SHA/4签名核验 |
| P5 | 真实OS no-clobber | 已有root拒绝，原树逐文件保持；macOS原rename、Linux原renameat2各须本机证明 | macOS通过：旧OS14拒覆盖，final payload实际EXCL1；Linux未验 |
| R0 | 包内启动 | 从安装bin运行help/version/能力与真实项目功能；不依赖构建缓存或源码helper | 通过：final安装包help0/default runtime与recipe featureoff5；真实项目功能另列R3/R4 |
| R1 | 整体迁移 | move/copy整个QA包到独立newroot，包外cwd执行；CLI/helper相对路径与pin保持，原artifact身份可核 | 通过：final整包复制/迁移、包外cwd与原字节保持；source receipt不冒充新build |
| R2 | PATH无Cargo/编译工具 | 运行env PATH剔除Cargo/rustc并留必要OS工具，实际功能完成；不是构建--offline的替代 | 通过：final runtime PATH=/usr/bin:/bin:/usr/sbin:/sbin，无Cargo/rustc |
| R3 | source不可用/受限 | 受控源路径不可访问或独立无源环境运行并捕获访问事实；仅改cwd不够，不改正在冻结的repo制造测试 | 通过有界Blueprint写/单Save/冷开：同deny profile、source/cache catcontrols及8字段完整比较；非所有domain/嵌套helper sandbox |
| R4 | 真实helper执行 | final包+正式cellfn source/digest/显式验证grant，真实child运行/输出/退出/reap与原jobs/credits退休；import不自动approve | 通过final真实scalar helper：显式grant、screen/console、jobs1/credits2→0、revoke/Stop/Close与作者纯度；不称Stop当刻kill |
| R5 | 缺helper | 在复制QA包移出helper，保manifest/CLI原pin，明确拒绝与原请求/无作者变化；不查源码fallback | 通过新包typed negative：missing为host/unavailable/cell.library.helper_manifest、scope/source完整且脱敏，重复观察稳定 |
| R6 | helper篡改/错pin | 复制QA包中坏字节/替代合法但错误摘要helper；原CLI pin必须拒，单改manifest不变成授权 | 通过新包tampered与有效签名wrong-pin；改manifest也不授权，原CLI保持 |
| R7 | 原helper/Run隔离 | 若scope触发stickyq，停止/新Run不清原supervisor；未排空保原Host/receipt/credit，不能由installer授权重放 | 限已测：真实原jobs/credits排空与6原Popen0；未在C7实际触发sticky quarantine，Native pending-start Cancel未覆盖 |
| U0 | 新安装存在/外来目录 | 默认output存在拒绝；update仅管理器完整旧树，坏schema/manager/platform/签名/hash/symlink/额外文件先拒 | 通过旧a47 OS14：存在/外来/hash/symlink/额外项拒绝；不倒填新payload重跑 |
| U1 | update前验证 | manifest 精确 int1（拒 bool/float）、重复键/非有限数/128 KiB 实际读取预算与未知描述字段策略； manifest先于固定有限目录扫描；foreign subtree不递归；preflight失败旧树完全不变且仍可运行 | 通过旧OS14严格版本/重复键/固定有限树路径；代码未变；128KiB/非有限数纯回归边界不冒充每项真实OS攻击 |
| U2 | 成功managed update | 旧树指纹稳定到真实原子exchange，新CLI/helper/pin/manifest一致、已部署功能运行 | 通过final-managed-update-02：author→runtime-render既有签名payload，EXCL1/SWAP1/全bytes/sign/help0；不是semver升级或新build |
| U3 | prepublish失败 | 确切build/stage/签名/source/pin失败发生在publish前，旧全部SHA与launch保持；不要只用fake signer证明 | 通过旧OS14真实拒签前发布拒绝；曾有QA截断夹具unexpected保留，不称新payload重跑 |
| U4 | postpublish/rollback | 记录真实失败stage与原OS结果，rollback成功须完整旧树/可运行性证明；未证明未安装则保stage/lock | 通过旧OS14：实际OS rollback，postpublish失败由QA注入；新payload未重跑此fault |
| U5 | installed cleanup failure | 已安装事实与清理失败分开，原stage/lock恢复路径清楚，禁止当未发布盲重试 | 通过旧OS14：已安装且清理失败保留恢复状态，fault由QA注入；不称未发布 |
| G0 | installed GUI attach | exact GUI App与installed CLI身份、startup选择，原端点/权限/作者/运行合同 | 通过最终窗口：App0af8/7d3与CLI97e/2244、instance20306/原81464、同Run连接，原wait0/endpoint空 |
| G1 | 首版承诺完整链路 | 依本轮限定承诺选author/headless/GUI/runtime/Recipe，完整回执/保存冷开/停止排空；不把不同profile混为同一次测试 | 本轮限定链完成：旧a47 OS14/Recipe、final2244 Native/managed-update和最终GUI分窗；GUI一次click即时AX、Pause双48.497179644/Resume49.162050081/Stop、author query/status与20文件exact |
| X0 | macOS签名范围 | adhoc真实签名日志/安装运行；明确非Developer ID、公证、sandbox或任意Gatekeeper分发通过 | 通过macOS ad-hoc签名/运行范围；Developer ID/公证/Gatekeeper跨机器未验 |
| X1 | Linux | 原平台probe仅Darwin；需真实Linuxnative helper/CLI/build/renameat2/运行；无可用环境时写实际待验 | 实际未验证Linux native/build/renameat2/runtime |
| X2 | Windows | 脚本当前明确拒；不假造Windows支持、不引入TCP/Wine/模拟进程替代；产品平台目标另列 | 实际未验证Windows；当前脚本拒绝，不以Wine/TCP替代 |
| O0 | pathtrace可选 | final包功能声明/inspect/render/保存来源/新目录/完成标记，原budget/partial/failure限制不变；仅feature编译不足 | 旧a47 relocated installed Recipe inspect/render已核；新2244仅含feature，未重跑Recipe实际，不混来源 |
| O1 | oidn可选 | 编译+明确Native SDK/selector/原保存选择+实际denoise；不把off拒selector称SDK验证，不fallback Off | 仅oidn feature构建；Native SDK加载/真实降噪未验，完整RSS上界未证 |
| D0 | 文档/平台限制/阶段交付 | 实际边界、日志、来源与未验项同步；独立阶段仅按已验收范围交付 | 本轮macOS限定范围完成，代码与文档同一独立阶段提交；X1/X2/公证/SDK/Native Pending Cancel/RSS等后续milestone明确未验，不虚构提交SHA |

当前pure17在 `/c7/root-pure17/result.json` 为17通过/exit0，原两installer与checker/registry
before=after；其registry身份d33f2f不改写为后来的manual审计SHA。仅证明编排double，
不关闭真实OS/签名/运行门，也不与checker18或旧14合总。

历史 pure14 可以说明fixed layout、feature筛选、pin先后、source变化拒绝、更新/rollback编排
等分支有回归；该窗口的 signer/verifier/mover/sync/build是doubles，不能关闭P3/P5/R/U的
真实OS/运行门。历史 pure10 不与 pure14 相加，也不覆盖当前 a5525e/29266f 脚本，前阶段或C7不同feature结果也不合成独立总数。

平台可用性只读记录为 `/Volumes/App/codex/Cell-editor-cli/c7-preflight/platform-probe.json`：
Darwin arm64、已装aarch64-apple-darwin与wasm32 targets，Docker/Podman/Wine未发现；没有
Linux/Windows运行、container启动或crosscompile证据。此文件读得到，但不替代平台实测。

C7实际证据填入[记录模板](cell-editor-cli-c7-evidence.md)，用户发行说明见
[安装合同](cell-editor-cli-distribution.md)；旧 prep 源/结果保持历史，最终以 C7 冻结输入执行。


诊断修复新增窗口单列：原a47的R3/R4/Recipe及Root核实际OS14不回填新source。旧missing
helper raw没有原诊断code，仍不足证明具体policy rejection；后来2244新包已补三negative与
success/control及新payload managed-update-02，不回写旧raw。Installer原逻辑无改，不以反复重跑
OS14替代缺少的新runtime证据，也不为新diag增加wire grant或操作。


最终证据：build-final-qa/root-installation-review.json、qa/installed-final-runtime-01/
final-runtime-summary.json与root-final-runtime-review.json、qa/final-managed-update-02/
summary.json及root-review.json。六个原Popen都wait0/端点清空，full Git到runtime_end零漂移；
最终GUI另见qa/installed-final-gui-01/final-gui-api-summary.json及root-final-gui-review.json：
G0/G1已验收，Native Cancel/OIDN SDK/Linux/Windows/公证/RSS等未验不填PASS。02之前01 QA TypeError发生
发布前，02仅修QA，旧失败保留，不冒充生产修复或两次成功update。

本轮范围完成不取消X0的Developer ID/公证/跨机器Gatekeeper限制，X1/X2与O1保未验，
Native pending-start Cancel和完整RSS等也进入后续milestone。未实测C7 sticky quarantine、
Stop当刻kill和全部domain/profile不能由既有成功推导；无需为本轮收口再新增测试门。
