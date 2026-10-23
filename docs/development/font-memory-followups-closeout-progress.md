# 字体后续重点收尾实施记录

2026-10-23，用户批准[实施计划](font-memory-followups-closeout-plan.md)的 C1 → C2 → C3 → C4 及明确列出的旧代码清理。
基线 main `52b35d0c42bd0e2e3525482c69ef9641f7930465`，集成分支 `codex/font-followups-closeout`。
编码代理使用 GPT-6.1 Sol / High；独立测试与实际运行代理使用 GPT-6.1 Sol / Low。
四阶段实现位于独立工作区，完成后按阶段整合、验证、同步文档并提交。

## 当前状态

| 阶段 | 实现 | 测试与实际运行 | 提交 |
| --- | --- | --- | --- |
| C1 Button 最终样式一次应用 | 已完成 | 自动回归、Native 两态视觉、Web 主题运行；限制见下 | `1be3ac7c` |
| C2 Plot 合同回归 | 已完成 | 22 独立测试通过；正式 Native Player VM 实际参数更新 | `34b6d03f` |
| C3 Inspector 有界观察 | 已完成 | EUI 1068、Scene 66、components 318、GPU 1；Native/Web 字段观察与重开完成，平台限制分列 | `750910f2` |
| C4 流式报告与旧接口清理 | 已完成 | 探针、完整报告、十轮采样、Native/Web Showcase、Editor 5 项及 wasm 均通过 | 本页随 C4 提交 |

原始生成物统一在 `/Volumes/App/codex/cell-font-followups-review-2026-10-23/implementation/`。
旧字体性能、生命周期与平台验收证据保留原来源，不自动换绑新源码或新二进制。

## C1：最终样式一次应用

声明式 prepare 直接组合主题、preset、作者覆盖及运行时所有权，内部一次提交最终 style 和 size 元数据。
删除临时 Button 和 commit 阶段的 preset 重放；保留既有真实 Layout 标记及公开 set_size 重复应用含义。
新增矩阵覆盖默认/三档、显式字号与几何、重复主题、样式所有权和预先失效。

独立 Sol 6.1 Low 验证：定向 21/21；完整 EUI 1060 通过、0 失败、9 忽略；Showcase 56 通过、1 忽略。
Native Release、四包 wasm check 和实际 Trunk Web 构建通过。主代理复核冻结源码及四张两态截图。
Native 实际观察 Button 深浅两态与文字/几何；标准 bundle Quit 成功且 PID 退出。
CUA 主题调用及部分只读回读超时，后态 CG 截图证明部分动作已生效，但导航/视口变动归因不明，
Native 焦点稳定与完整切换操作链仍不计通过。未因工具问题修改产品或放宽输入门。
Web 在 1710×952、DPR2 的实际 Canvas 上完成 Dark→Light→Dark→Light，按钮文字和几何稳定；
可见 c 跨主题保留，重新聚焦后单次 z 得到 cz。多字符工具请求只观察到首字符，不扩称完整输入验收；
浏览器告警/错误记录为空，自有服务、标签及 Native 进程均已关闭。

保留首轮旧 rlib 误复用日志（导入保留了早于基线构建的 mtime），清理缓存并正确刷新源 mtime 后原失败通过。
随后新增矩阵对完全无样式 Button 的默认 padding 预期不符，按现有主题管理合同纠正并补初始几何断言，
未削弱 Paint/Layout、所有权与预先失效检查。后续导入统一不保留旧 mtime。
文档、fmt、diff 检查通过。完整原始来源、SHA、工具错误和运行限制见[C1 回执](evidence/font-memory-closeout-2026-10-23/c1.json)。

## C2：Plot 合同回归

生产采样、预算和调度没有变更。两项旧空点预期改为按系列精确比较旧分段与点序；
双参数 a·b·x 夹具验证半写 tuple 不被接受，完整参数只推进一次 revision，最终结果保留原数学精度。
各系列可在不同安全点完成，不增加跨系列同帧发布屏障；新增非有限结果、空定义域清图及 Stop 身份退休回归。

显式 features=hosts、正式签名 helper/pin 与独立 Helpers 布局下，22 个独立测试、24 次执行通过：
两原 exact 各 1、Plot Host 8、driver 4、暂停输入 1、输入帧 7、Run 生命周期 1、领域准备失败回滚 1。
零匹配的 plot_sampling 筛选被拒绝计为通过，原日志保留，配方改用实际列出的 driver 测试。

本次新构建正式 Cell Player 包，搭配不可变已发布课件（SHA 11e0eac34ec1e27329bb22fb3f224c3025cb2f568e04a7df5bb7f80f7f0d34db）。
功能包使用普通 Release：LTO=false、codegen-units=16、strip=debuginfo、debug=0；
没有发行或性能结论。测试 helper 与运行包 helper 哈希分列，未混用 pin。
实际 Native 激活窗口后进入函数画廊，聚焦数值框把 a=1 改为 2，b=1/c=0 保持；
主代理查看前后截图，正弦振幅、指数曲线更新，五曲线与定义域/间断缺口可见。
键盘批次工具超时后只读恢复与同 PID CG 截图确认了后态，未重放输入；窗口未激活时的无效果动作未计通过。
标准 Quit 成功且 PID2033 退出。逐帧 Sampling 连续性由完整点序回归验证，截图只证明实际终态；
本阶段未新跑 Web Player VM。初始二次式在当前视口有裁剪现象，按测试收尾范围记录，未扩大为课件视觉修复。
文档、fmt、diff 检查通过。来源、精确命令、产物和限制见[C2 回执](evidence/font-memory-closeout-2026-10-23/c2.json)。

## C3：Inspector 有界观察

Collapse 使用固定潜在槽和每项正文 clip，Visibility 仅公开活动子项；InputNumber 复用单一语义描述，
补齐有界只读叶节点。祖先定位与子树收集共用 clip/translation 合成；不开放 guarded 数值写入。
部分正文绘制可超出祖先布局 bounds，实际 Host 取点仍须同帧 hit-test 核验，不能把所有绘制像素当可操作点。

Sol 6.1 High 独立源码审查无阻断项；补充正向 guarded Focus/自动滚动回归后，
集成完整 EUI 1068 通过、0 失败、9 忽略，真实 Cube 模板 2、完整 Scene 前端 66、真实 GPU 回读 1 通过。
实际产品 hosts feature 的六包 wasm 检查通过；完整 components 和最小 Scene-only wasm 暴露两项旧基线问题，
原日志已保留：旧导航测试仅发 Space down，现改正式按下/释放并保护 down/idle 不触发；
Scene-only Web 音频 Adapter 的现有 wasm-bindgen 依赖改由 scene 自己启用。
新增 eui_components→input 仅为测试依赖，精确登记边界规则和理由；Cargo.lock 只增加该内部边，
所有 641 包的名称、版本、source、checksum 不变。修后完整 components 318/318、
原最小 Scene-only 五包 wasm、fmt/docs/diff/依赖边界检查全部通过；原失败日志继续保留。

正式源码不含私有 QA hook。生成目录的只读诊断构建绑定集成生产源，实际 Native 中选中 Cube，
观测长度 2.8、字段身份、滚动后可见几何、原 Input target 和实际提交 mesh 批次；
折叠完成与对象切换后旧字段 RootUnavailable，重新展开恢复。正常退出并重开后，
作品持久身份和值保持，Session/Widget 身份更新。完整权威查询终页 next_cursor=null，
Project revision=6、Document revision=4、dirty=false、author cursor=0、Undo/Redo=0/0；
Content/project.json 未改变，重开后的完整语义快照相同。

Web 构建、启动与 DPR2 Canvas 已验证；早期正式目录导入被工具取消，未能通过该入口导入 Cube 项目。
工具要求 Chrome 扩展启用文件网址访问权限，IAB 替代不可用。用户已允许开启，
但浏览器工具策略拒绝 chrome://extensions/ 并禁止替代路径绕过；用户随后确认已手动开启。
新 Chrome provider/tab 上正式目录导入仍显示取消，不能继续归因为权限未开；随后通过正式新建项目入口完成实际验收，见下。
不将启动截图或编译结果冒充 Web 字段、作者状态与重开验收。Hidden/新 modal 场景仅有自动化覆盖。
主代理已查看展开、折叠、重开三张截图；折叠图中 Cube 消失早于折叠动作，
发生在首次 DPR 误校准滚轮落到场景视口之后，支持相机缩放解释；无相机矩阵，
该图只用于 Inspector 折叠观察，不作为隔离的 3D 渲染对照。原始与签名二进制 SHA 分列，
Mach-O 17 个 sections 内容一致，实际执行签名包校验通过。
细分来源与原始证据见[C3 回执](evidence/font-memory-closeout-2026-10-23/c3.json)。

用户开启权限后，正常 NewProject→NewScene→Hierarchy 添加 Cube→SaveScene 创建独立 Web QA，
不复用 Native 项目、不写入 IndexedDB 内部状态。保存后长度 2、Document revision=2、Project revision=3、
dirty=false，正文 digest e1874c8742f0fd13f86b86da992183d23235482d45baf73ee7a7f6efe467acdf。
有界可见中心命中同字段，原 Input batch1271 的 Enter/Move 命中该 Widget；滚动后几何正确更新。
稳定折叠与切换实体后旧 ID 返回 RootUnavailable，展开恢复同一保留 Widget。
正常 reload→OpenProject→同 Scene→同 Cube 后，四类持久身份、digest、revision、dirty 与数值均保持，
运行时 Widget 为新身份；reopen sequence52 与实际 mesh batch51 对应，健康提交且非旧 UI。
Web 私有 hook 的只读前后 focus/selection 与来源投影相同；完整 Session history/cursor 未公开，
因此不能将上述投影证明扩称 Native 的完整 Session 查询验收。原目录导入仍未通过。
Low 验证精确 tab 截图；一张误捕 Chrome New Tab 的 CG 折叠图已明确排除、原错保留，
主代理复核正确滚动图及结构化证据。精确折叠/重开图保存在 CUA 工具记录中，无虚构本机 raster/SHA。
本 Web Editor 使用绑定 C1+C3 的私有只读 QA 构建，最终 C4 Native/Web Showcase 另行重新构建验收。


## C4：流式报告与旧诊断接口清理

探针逐 stage 写入任务临时目录并释放 Value，首份 geometry 同样写入独立 spool 后释放。
最终文件与 stdout REPORT 用固定 8 KiB 缓冲读取，删除累积历史 Vec<Value> 和完整报告复制路径。
schema_version=1、字段、stage 顺序、几何、owner/cache 统计与原 stdout 事件语义保留；
文件从 pretty JSON 改为紧凑 JSON 加换行。临时目录遵循 std::env::temp_dir()，本次 TMPDIR 全部位于任务目录。
正常成功/错误返回关闭文件并清理 spool；强杀不保证 Drop，最终文件写入失败仍可能保留部分文件，
沿用原输出行为，不声称原子发布或零分配开销。

删除已退役的 FontCacheStats、BackendFaceCache::stats()、FontManager::parsed_font_cache_stats()
及相应导出，正式统计使用 BackendCacheStats/backend_cache_stats()；
删除 trim_unused_parsed_fonts() 别名，使用原 trim_unused_backend_faces()。
仓库内消费者迁移为真实后端计数回归；schema 1 的 retired 标志和旧零字段只保留在序列化出口。
这属于已批准的公开 Rust API 收敛，仓库外调用方需按[字体接口说明](../../eui/docs/fonts.md)迁移。
仍有效的 candidate 回归、ignored 冷探针、Unicode 断行数据、LICENSE/NOTICE 和历史证据保留。

隔离候选先完成报告器 5 项、字体 136 项（7 ignored）及六模式完整报告 A/B；
最终集成源重新构建后，报告器 5/5、字体 136/136（7 ignored）和六模式完整 A/B 均通过；
独立 High 只读审查未发现阻断。旧结论不自动换绑最终二进制。十轮内存采用相同工作负载、
cycle 2→10 低水位增长 <5% 且 <20,000,000 bytes，两条门槛同时满足才计通过。

最终新旧 CPU 探针采用同普通 release、相同 10 cycles / 4 atlases / mixed / size18 / DPR1 / width360 / repeat30，
每轮 live/drop 各 2000ms，不手动 trim。两组各 10/10 采样均在同一 drop 窗口内完成，退出码 0：

| 整进程指标（cycle 2→10） | old52 原探针 | C4 最终探针 |
| --- | --- | --- |
| footprint | 4,702,712 → 6,455,800 B | 3,998,200 → 4,030,968 B |
| footprint 净增 | 1,753,088 B / 37.278% | 32,768 B / 0.8196% |
| 两条低水位门槛 | 不通过，原失败保留 | 通过 |
| RSS 净变化 | +770,048 B | −524,288 B |

完整 171 stages、几何/owner/cache 统计和 104 条 stdout 记录按预登记排除项及 UUID 双射比较相等。
各 drop 的 active scopes/leased faces=0，ready/idle faces=3，owner value bytes=6096，
shaper owners/hint instances=2；每轮 live 仍有 4 atlas。没有过滤统计或用估算减法修饰物理测量。
磁盘报告为 old710,580/new413,685 bytes（pretty→compact），不是丢字段；spool 在两组后均清理。
瞬时 Value、I/O、分配器和后端页面均计入整进程，未独立量化各自贡献；本门不替代完整产品生命周期。

最终 Showcase 普通 Release Native 实际完成完整中文输入、末尾三个字符的选区替换、
InputNumber 42→43 文本确认→44 单次 spinner、公式 x²+1 Ready→错误清空旧式→恢复求根式 Ready，
Dark→Light→Dark 的输入值/公式保持。主代理查看相关截图，PID21513 正常退出并消失。
选区功能由精确替换结果证明，保存截图未独立证明选区高亮；真实 IME 未包含。
来源、原始报告与细分结果见[C4 回执](evidence/font-memory-closeout-2026-10-23/c4.json)。

最终 Web Showcase Trunk 构建通过，在 1710×896 / DPR2 实际 Canvas 上完成同一套 CJK、
部分选区替换、42→43→44、公式 Ready→Error→恢复和 Dark→Light→Dark 流程。
蓝色 123 选区和替换后的完整字符串均观察到；主代理复核选区、浅色输入与错误/恢复公式截图。
浏览器 error/warn 记录为空，自有标签及 18766 静态服务已正常关闭。
Native 使用系统 PingFang SC，Web 使用内置 Cell SimSun Fallback，平台字体来源分别记录。

最终 Editor 字体调用方回归使用当前集成源码编译，正式签名 function helper 来源、依赖源码、
编译期 pin 和运行前后 SHA 均复核；单线程实际执行 5/5 通过（1692 filtered，3.89s），
覆盖材质/配方故障退休预览 Draft、字体命令复用真实预览、保留已确认编辑并消费迟到保存、
以及真实焦点保持下的未确认参数退休。没有用零匹配筛选或运行时 pin 回退代替验证。
Editor 首次测试构建 1902.56s 成功，普通 release/JOBS2，未换 profile 或重复重建。
最终 Showcase 单测 56 通过、1 ignored；GPU 222 个相关文件与 FontAtlas 生产实现范围逐字节相同，
沿用 C3 实际 GPU 提交/回读 1 项通过，未伪称 C4 重新运行 GPU。

最终 eui / eui_components / eui_winit / render / ui_showcase / scene_editor_frontend / cell_player
（cell_player/hosts）七包 wasm 检查通过，退出码 0，耗时 12.88s。
最终集成源码 fmt、880 Markdown 文档、依赖边界与 diff 检查通过。全部自有应用、测试标签和服务已关闭。
四阶段收尾均已完成；这轮提交保存在独立收尾分支，没有再次合入 main 或推送远端。
原 F0–F4 的完整产品生命周期、真实 IME、跨显示器 DPR、音频听觉等未验范围仍按原验收记录保留。
