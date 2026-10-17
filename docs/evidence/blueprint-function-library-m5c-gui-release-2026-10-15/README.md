# M5C GUI 发布包与隔离冷缓存运行证据

日期2026-10-15；状态draft，`phase_commit: null`、`head_verified: false`。本目录精选Root实际GUI操作的原件，文档整合期间未改源码、未Cargo、未操作GUI。M5B静态publisher/Controller与第四轮完整App结果见 [M5B](../blueprint-function-library-m5b-2026-10-15/README.md)，M4是否总完成仍单独核对。

## 正式 GUI 导出的两个实际包

Root在Native通过正式FileSetMain与Save设置并保存入口，再经文件菜单分别导出Native/Web目标。事件逐步OS菜单录屏没有单独提供，因此这里区分Root操作来源、实际产生的包、静态独立复核与后续GUI导入运行的证明。

[NativeTypedRun.cellpack](packages/NativeTypedRun.cellpack) 与 [WebTypedRun.cellpack](packages/WebTypedRun.cellpack) 逐字节相等，各 **260601 bytes**，SHA256 **`482801deee6870236dcc05f8b97d00380b2be084ce9d7951240fe182b9f71def`**。这是物理资源包SHA；函数包canonical digest为 `9155be816ce1fd976525e75bbc17c2d7ea9e2f203e0a8fc2ada2e2b0533d529f`，module digest为 `5ba35a945ace5290d7451b7ca5b52f42c50d26cab6257c4f33f357b5baacbc22`，三种身份不混用。

[独立静态审计JSON](audit/gui-export-package-audit.json)、[原报告文本](audit/gui-export-package-audit.md.txt) 和 [审计脚本](audit/gui-export-package-audit.py) 保留 **151项通过** 的字节/结构检查：gzip单member、CELLPKB1/schema1；两资产、完整archive.0000；实际license和全部归档文件；3节点3连线及完整来源/复合参数。该审计不运行Rust codec、WASM指令/profile validator或guest，不能替代GUI执行证明。它没有泛化声称任意用户字面量或WASM都不含秘密。

## 新 Native 项目正式导入与重新授权

Root在新 `NativeTypedReleaseQA.cell` 中通过正式GUI导入Native包。未授权时原应用拒绝执行，提示批准精确9155…包；重新批准后Run `30dc93e32fdc` 输出“Native typed：复合参数已生效”并停止。初始截图中还保留旧Run日志，不能把所有历史行都归到新导入项目。

![新项目未授权拒绝](native/native-release-import-needs-grant.png)

![批准后新Run输出与停止](native/native-release-import-output.png)

这里证明确切代码随资源包携带、Project导入身份映射、执行授权单独建立；包本身没有携带有效Session执行授权。

## 正常退出后的新进程与冷缓存

Root正常退出旧PID75104，使用已打包debug应用的新PID **78268** 打开同一导入项目；[launch原记录](native/native-offline-launch.json)、[PID原件](native/native-offline-pid.txt)、[runtime原日志](native/native-runtime-clean-cache.log.txt) 保留。launch记录HOME、CARGO_HOME、RUSTUP_HOME均unset，PATH仅 `/usr/bin:/bin:/usr/sbin:/sbin`，新的 `CELL_USER_DATA_PATH` 与专用TMPDIR；不依赖Rust工具链PATH或原user-data缓存。

本次独立复核实际bundle executable SHA256为 `38c39fccfc664cfe204b2b8aa97fce40fd6b6f327238bea72999f05ec3ebac8f`，与launch一致。[原bundle build metadata](native/cell-dev-build.json) 的源码上下文是dirty `6a176cdc…`、debug、ad-hoc签名；其中pre-sign cargo artifact摘要不是最终bundle executable摘要，不能混同或宣称与第四轮lib-test HEAD一致。

新会话重新批准后，实际Run **`65b81171e48e`** 输出同一caption并停止：

![隔离冷缓存新进程输出](native/native-clean-cache-output.png)

[完整作者查询](native/native-release-clean-cache-author.json) 来自新项目 `project:01a13d71-20f4-7551-a426-a76339b9d179`，资产 `asset:faeef034-c93d-51a1-8f73-650a1072550b`，PR2、document_revision0、dirty=false，`snapshot.next_cursor=null`。导入按正式规则重映射身份，不声称与原项目JSON逐字节相等。Native已完成此条新项目导入→grant→run→退出→新环境/新PID→grant→run链。

这是**冷缓存与进程环境隔离**证据，没有设置或证明OS断网；文件名中的offline不把其提升为airplane模式验收。runtime原日志只含窗口move warning，caption输出与Run来源以实际截图和查询为证，不从该日志捏造输出文本。

## Web GUI 已完成链与失败的全面禁网尝试

Web正式包导入新项目、GUI编辑caption、拒绝未授权、批准后运行，以及冷reload/重开后重新批准再run，见已收证的 [D4D GUI原件](../blueprint-function-library-m4d4d-gui-2026-10-15/README.md)。其冷重开Run `5707a3fdbd76` 输出“Web typed：发行包导入后编辑成功”；没有Web完整作者JSON，因此不声称和Native相同的逐字段比较范围。

随后Root尝试CDP `offline=true`，连本地 `http://127.0.0.1:18125/cell-function-wasm/worker.js` 也被阻断，Run `38762922eafb` 显示 `cell.wasm.worker: worker failed`。[原网络事件](web/web-network-offline-first-events.json) 记录该Worker GET及 `net::ERR_ABORTED`；原失败图完整保留：

![CDP全面offline使loopback Worker失败](web/web-network-offline-first.jpg)

Root已恢复 `offline=false`。支持的离线分发形态是**完整本地静态服务**：保留本地HTTP/Worker加载能力，应用资源和函数包不依赖远程源。不能据此宣称浏览器全安装缓存、禁用loopback时reload或airplane可reload。静态服务原始结果现已补齐：[库存JSON](web/web-static-inventory.json)、[原报告](web/web-static-inventory.md.txt)、[启动器](web/start-offline.py)、[完整使用说明](web/OFFLINE-README.md.txt)。实际11文件合计230320933字节，45项静态检查通过；[真实HTTP smoke](web/web-static-server-smoke.json) 启动该脚本于独立临时loopback端口，全部11个文件GET的200状态、长度、完整SHA、MIME、COOP/COEP/CORP和no-store响应头通过，并已回收服务。未干预Root的18125服务。首次checker误把合法HTTP header大小写当成缺失，[失败JSON](web/web-static-server-smoke-first-header-case.json)与[失败log](web/web-static-server-smoke-first-header-case.log.txt)保留；修checker大小写不敏感比较后通过，没有为此改变runtime。

可重放启动命令为：

```sh
python3 /Volumes/App/codex/cell/blueprint-function-library/m4d/d4c/start-offline.py --port 18125
```

需要已安装Python3与相应浏览器能力，脚本和完整 `web-dist/` 必须同级；复制到本仓库的脚本是证据副本，旁边未放230MB发行文件，不能直接当自包含应用启动。runtime库存的主WASM为227885295字节，HTML显式传入实际hash文件并核SRI；所有相对引用存在，无固定CDN/远程API。App bridge/runner/worker同源HTTP加载完整，通用独立probe的默认pkg路径不属于App实际启动链。recipe的HTTP检查不运行浏览器/guest，不能替代另列的GUI成果，也不证明恢复offline=false后又进行了一次额外GUI任务。

## constructor修补后静态发行身份刷新

旧库存11文件230320933字节、45静态检查和旧HTTP结果继续保留，不能套用到新构建。最新
[constructor-final库存](web/refreshed-runtime/web-static-constructor-final-inventory.json)与
[原说明](web/refreshed-runtime/web-static-constructor-final-inventory.md.txt)记录实际 **11文件230326384字节**，
**65项静态检查通过**（原45项条件，加旧6件原证据未变、旧11文件完整归档、3个transport文件同字节）。
主WASM为 `cell_editor-aa1dc87845f3f2b1_bg.wasm`，**227890742字节**、SHA256
`3ddb61491c7643504792510b4d1265d0cc41e63872be65a18248b4663ef0b40b`。

[最新HTTP smoke](web/refreshed-runtime/web-static-constructor-final-smoke.json)实际启动相同launcher于独立临时
loopback端口，11文件HTTP200、完整长度/SHA、MIME和COOP/COEP/CORP均通过，随后服务已关闭，未触碰18125。
[新recipe说明](web/refreshed-runtime/OFFLINE-README.md.txt)与[未变启动器](web/refreshed-runtime/start-offline.py)
分别保留；旧dist完整存于Q的 `web-dist-query-fixed/`，原inventory/smoke/helper六件SHA未变。
新版helper也另名，未覆写旧结果。本次静态与HTTP检查没有运行GUI或guest，不代替D4F实际UI验收。
强制offline、file://、无HTTP缓存启动的限制保持不变。

## 浏览器实际落地下载：观察与工具边界

Root在Web完成FileSetMain、Save，并进入“文件→导出已保存运行包→Web”的HTML下载对话框。CUA等待download事件**超时**；期间还混有用户对Chrome的操作，故不确定最终触发下载的主体，不能写成工具download事件成功或一定由Root点击完成。

操作结束后，Root在Chrome Downloads观察到Today条目 `Resources (1).cellpack`、来源 `http://127.0.0.1:18125`，Show in Finder定位实际 `/Users/wcr/Downloads/Resources (1).cellpack`。[过滤UI原摘录](web/web-download-ui-excerpt.txt) 非空，包含该文件名、来源与blob链接；这不是完整窗口录像，也不据当时foreground app推断所有操作归属。文件随后迁至Q，原路径保留软链接，[原始receipt](web/web-browser-download-receipt.json)记录位置与工具限制。

实际落地 [WebBrowserExport.cellpack](packages/WebBrowserExport.cellpack) 为 **260429 bytes**，SHA256 **`3ed95b2f78c0ad06b26c306f8aa9244644c8654310da81d7d77972b9ef56cc65`**。它来自Web新项目 `project:01a13d69-1dc0-7a01-87bf-5cb28e519e67`，与先前Native导出的两个260601字节包不是同一物理内容，不合并SHA或套用先前151项全部结论。

本次[独立有限内容核验](web/browser-download-content-verification.json)核对实际字节SHA、8MiB限额的单member gzip无尾随、CELLPKB1/schema1与1MiB内manifest，明确解码两资产的数组document JSON；正文包含已保存caption“Web typed：发行包导入后编辑成功”与精确9155…函数包。两个主document均匹配各自saved image，saved image正文hash正确；原Downloads软链接实际指向Q文件。这个静态落地证明独立于CUA事件等待是否成功，不额外声称正式Rust codec、guest执行或触发者已验证。

## 当前源码门禁补充

第四次full App的1157/0/50继续作为历史快照保留。之后constructor摘要限额修补、1158/1/50的recipe-worker fixture原件及准备修正，再到最新完整App **1159/0/50，367.14s，exit0**，均见 [M5B六轮报告](../blueprint-function-library-m5b-2026-10-15/full-app-review.md)。Root20项M5源码与UI修补/D4F GUI分界保留；M4整体结论及兼容升级的Undo/Redo/restore仍待各自owner完成，不从正在运行的升级操作推断成功。

## 身份、复制与限制

[receipt](receipt.json)区分各项已验证边界；[manifest](manifest.json)逐份记录原绝对路径、原字节SHA与副本SHA。二进制包与图片按字节复制；文本仅裁去末尾空白并保留一个LF。原完整生成物在 [/Volumes/App/codex/cell/blueprint-function-library/m4d/d4c](/Volumes/App/codex/cell/blueprint-function-library/m4d/d4c) 和 [/Volumes/App/codex/cell/blueprint-function-library/m5](/Volumes/App/codex/cell/blueprint-function-library/m5)。

本目录不复制本机完整app bundle、整个QA工程或Webdist作为仓库交付物，不声称自包含独立应用发行已完成。50项ignored未由fullApp执行，M4总阶段状态、最终commit、Web本地服务已由实际HTTP重放核验；其余完整发行门由Root整合后分别核对。

原Native runtime log在Root继续操作时追加了窗口warning；manifest标明本目录保留的是捕获时日志，原文件对应前缀SHA仍吻合，不把副本写成当前完整日志。

constructor重建时，旧Native bundle已完整迁至Q `native-app-query-fixed/Cell Editor.app/`；其metadata原SHA及最终executable38c39…均重新核对吻合。manifest补记归档原件路径，当前 `native-app/` 是另一构建，不能把新旧bundle摘要混用。

## 最后收录的 App 编译门与选定来源

constructor第二次full App为1159/0/50、367.14s、exit0；其后Root session2167收wasm all-targets exit0，
[原始日志](audit/app-wasm-constructor-final.txt)Finished12.73s，全部警告保留。精确wasm argv和单独机器
result JSON未另提供，receipt明确exit0取自Root收集的终态，不补造执行记录。

[当前选定M5源码清单](source-final-current.json)为21项：Root原20项加recipe-worker测试正式setup发布修正。
旧20项清单继续保留，UI query-budget/D4F源码仍属独立边界；这不是全部source清单。
NativeMissingSourceQA的missing/restore实际GUI仍由对应owner准备和验收，不提前宣称M5全部完成。

## Root 提交前原件与副本核对

日志副本仅移除文件末尾多余空白行；原始运行文件保持原样。
[规范记录](root-terminal-log-normalization.json)与各copy manifest分别保留原件及当前副本SHA。
历史自检是当时快照；本次依当前副本重新核对，不改变任何测试结果。
