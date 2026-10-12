# RT0 V03c：来源分段与权威账本高水位

日期：2026-10-12。基线：`76e70ebb62eb13181fbab4e26d4240cb93045b08`。
本版继续 RT0-02：真实来源阶段与 managed CPU／GPU峰值口径；不改变材质算法和原验收门。
RT0及整份RT0–RT9计划仍开放。

## 实现边界

来源侧在既有唯一Loader／asset preparation／canonical adapters内发借用Copy事件，默认None。
19个固定阶段覆盖Load、ModelPreparation、实际source读取、工具／profile哈希、缓存检查、
Node子进程、转换输出读／发布、CanonicalImport、SourceMetadata、Projection、唯一primitive／mip解码、
Trace适配、builtin、composition、HDR／EXR读／解码、raster准备。
没有新文件读取、source／receipt／cache key／profile／取消／超时／ID规则或解码器。
借用observer跨原importer await，不逃入新任务，不进作者或PreparedScene状态。

Host collector固定slot／stack，本机inline owner **1120 B**按实际sizeof准入，无逐来源Vec／异步持有。
它不在事件边界调用CPU stats／collect，避免为计量提前销毁owner。
Begin／成功End配平、Load成功、Composition一次与实际Raster outcome一致才允许成功报告。
仅Raster可以HandledUnavailable：Trace合法而raster独立不可用保持原规则，不授raster成功。
取消／错误未闭阶段不补成功，未运行阶段ran=false／wall=null，warm不伪0秒Node转换。

CanonicalImport是**整个canonical组装父scope**，包含metadata／projection／decode／adaptation，不能称纯parser；
Load／ModelPreparation等父子跨度不能相加。严格replay的提前工具／源文件校验在Load事件之外，
仍包含于既有source_load_and_prepare总段，未为计量增加校验读取。
所有时间为Host墙钟，Node子进程时间含startup／IO／原20ms轮询，不是纯codec CPU利用率。

DeviceBudget新增固定Copy `peaks()`：physical／reserved／resident bytes、unique resources、submitted frames。
只在原authority锁内成功新key reserve、resident commit、frame insert更新；短生命周期也不被Host抽样漏掉。
共享key只记一次；失败准入不提高peak；rollback／drop／retire／invalidate保留历史。
各field为不同时间的独立最大值，不能相加。State增加40B由现真实Ledger布局自动纳入CPU metadata，未手写旧数字。
这里physical是账本声明的managed charge（含reservation、resident、pool／frame／旧新重叠），
不是驱动VRAM；opaque管线0收费的实际backend字节仍为null／unknown。
原CPU reserve账本已精确更新全局managed peak；未重置或用边界差值伪造阶段peak。
两者仍不证明完整512MiB生命周期或RSS，Node及其它未计量内部范围保留。

## 真正冷／热缓存

新增Native进程Host配置 `RAYTRACE_ASSET_CACHE_DIR`，只选派生缓存位置：默认原target/asset-cache，
选择须非空绝对路径且<=512B，长度纳入原metadata上界。key／profile／receipt不含该位置。
此能力允许用专用空QA目录自然运行真实转换，无移动／删除共享cache、修改配方或人工延迟。
纯helper回归验证路径规则；下列实际运行才授cold／warm和身份等价。

## 编译、测试与失败记录

| 验证 | 结果 |
| --- | --- |
| Arena lib | 180 passed / 0 failed / 15 ignored |
| Headless | 6 passed / 0 failed |
| Render lib | 453 passed / 0 failed / 33 ignored；含9新peak回归 |
| 既有encoded work实际GPU | 两ABI×呈现开关、多chunk与ticket接受通过 |
| 既有Job调用方实际GPU | 17 passed / 0 failed |
| 固定NoWake原预算／所有权负例 | 两ABI与原receipt排空通过 |
| Native build / Arena wasm check / render feature-off | 通过 |

新来源CPU回归覆盖真实带PNG的GLB、公开prepared输入word摘要／驻留布局／profile等价、
截断GLB与提前取消、129mesh Trace成功而Raster独立不可用，以及事件槽／错序／容量／路径规则。
公开digest证据不当作CPU直接比较私有GPU buffer；实际两ABI raw门如下保留。
Peak九回归覆盖无中间查询的短生命周期、alias／waiter、旧新重叠独立max、失败／overflow、
frame-only／retiring／invalidation保留、zero-byte opaque资源count、Copy查询无保活／额外metadata增长。

首轮新增测试调用Core私有gpu_scene_bytes无法编译，已改公开digest等价并保持封装；
另新增JSON字段触发编译期macro默认128展开上限，最终三字段构造后插入原报告，
未提高编译递归或运行时报告限额。原arena-lib-tests-01／headless-tests-01、02失败日志保留于QA目录；
最终命令与退出码见 [validation.json](validation.json)、[callers.json](callers.json)。
两个工作区格式、568份文档、依赖和diff通过；128条原编号、原计划SHA与最终sourceSHA核对通过，见 [gates.json](gates.json)。

## 实际原门

固定V03b／V03c二进制，串行Apple M4 / Metal；12个真实进程。
原Cornell／Materials／Rover及Cornell Extended8保持256²、16SPP、原seed／相机／灯光／来源。
四类NPY与PNG对V03b逐字节相等；Cornell report Off／On及当前Compact4／Extended8五payload也相等。
同ABI输入／frozen recipe／shader/profile身份全部相等，仅必然不同的executable_path排除，两个binary SHA保留。

| 当前正常配方 | GPU账本peak／current B | CPU managed peak B | Node实际运行 |
| --- | --- | --- | --- |
| Cornell Compact4 | 11,462,592 / 6,219,712 | 23,774,442 | NotRun/null |
| Cornell Extended8 | 11,462,592 / 6,219,712 | 23,773,099 | NotRun/null |
| Materials | 11,590,720 / 6,347,840 | 24,073,672 | NotRun/null |
| Rover默认cache | 157,261,440 / 152,018,560 | 505,406,424 | NotRun/null |
| Rover专用空cache | 157,261,440 / 152,018,560 | 505,406,889 | 1次成功；转换输出读／发布各1 |
| Rover随后热cache | 157,261,440 / 152,018,560 | 505,406,424 | NotRun/null；无转换输出读／发布 |

Rover每次唯一primitive／texture decode为249／23；HDR读／decode、canonical、projection／adapt各一次。
冷／热及原默认cache的完整输入／receipt身份和五payload逐字节相同，共享cache未改位置或清空。
所有正常min=max=16、invalid=0；原0.05秒whole-sweep诊断target16不改，实际1SPP、invalid0且排空。
十二份samples.npy已解码核对，见 [sample-count-proof.json](sample-count-proof.json)。
四张当前图已查看，原构图／噪声保持；这些是机制与原门，不是>=5cold/5warm的完整性能矩阵，也不授GPU driver cold。
数据见 [runtime-proof.json](runtime-proof.json)；来源与账本源码见 [source-proof.json](source-proof.json)。
独立只读复核另核对60个真实payload摘要、7对实际byte比较、三份Rover完整snapshot、原GLB/HDR/工具与独立重算key：
[independent-review.json](independent-review.json)、[independent-runtime-check.json](independent-runtime-check.json)。审计未执行Cargo或GPU，原日志与产物仍为本次实际运行证据。
全部原NPY／报告／命令／日志／二进制和专用cache在 `/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v03c`。

## 尚未关闭

历史raw恢复、完整原fixture成功／不支持／失败清单，>=5冷／热重复、8seed、16/64/256SPP及同耗时双轨矩阵继续。
Source及managed高水位不证明未计量的driver／Node／第三方working set，完整预算生命周期与RT4缺项保持开放。
实际Web／编辑保存重开、屏幕首图、map-ready细分及动态refit／denoise分类仍按各原条款推进。
[当前总清单](../../path-tracing-current-status.md)保留全部128条原编号及门限。
