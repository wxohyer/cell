# RT2d 作业快照验证

基线 `89b037cb`。本阶段为 Native 工作台和 CLI 增加同一份冻结参数的作业快照，
包含实际来源、转换工具、Prepared 输入与 shader 摘要，严格验证 baseline-1/v1。
协议见 作业快照（`../../../../arena/raytrace/docs/render-job-snapshots.md`）。

## 编译与回归

[命令及原始输出](results.json)记录共享参数6项、Prepared 摘要8项、Arena CPU 71项，
以及 Native all-targets／两个bin、default feature、两项 wasm、格式／文档／边界门禁。
Arena CPU 有4项明确忽略的硬件用例；本阶段另显式运行其中的 controller GPU 用例。
根 Cargo.lock 不变；Arena 仅增加已锁定的传递依赖 serde 为直接依赖，没有版本升级。

CPU 回归覆盖缺失／外来 header、未知和重复字段、nullable 缺失、大小／内存拒绝、
来源变化、shader 摘要、取消退款、独占新文件发布、相机原点和负零位模式。
格式检查器增加已登记 Arena owner／helper 的窄范围扫描及两项负例。

## 实际 GPU 与文件重开

[三例固定 seed](snapshot-equivalence.json)在 Apple M4 / Metal 上首次渲染、写快照、重开、
回放及重导出，退出均为0。PNG／beauty／albedo／normal 共12个文件逐字节一致，
也与 RT2c 基线一致；3份重导出 JSON 相同。这些单次耗时不是性能对照。

[自包含来源](source-replay-results.json)使用本轮生成的双Scene GLB，选择 scene 1 的
正交camera node 2，并读取小型HDR；实际输出128×64。重开后四个输出相同，JSON相同。
正常导出的locator为canonical绝对路径；改变本轮fixture源字节、HDR摘要、generation、
shader摘要或混入seed参数均拒绝，不创建输出。未修改用户模型和HDR。
初次采集脚本误用 `normals-rgb.npy`，渲染成功但采集失败；改为实际的 `normal-rgb.npy`
后在新目录重跑，原错误仍保留。

实际无窗口 Workbench controller 用例通过正常 LoadingFinished／pump_load 入口，
捕获自定义舞台、灯组、材质覆盖、正交投影、裁剪、aspect、请求SPP及曝光；捕获后再
改变seed／pose，旧捕获保持不变。写文件重开后两份RenderJob的线性图、guides和
最终RGBA逐字节一致，GPU error scope为空。未创建Window，不能代替实际按钮点击。

## 限制与失败记录

桌面锁屏阻止本轮Native GUI验收，已请求手动解锁；浏览器宿主尚未接入。
shadow catcher／接地天空盒和RT3以上仍需继续。配方不是Project资产，不写作者作品。
PNG与快照只发布新文件，已有文件拒绝覆盖；相关文件系统须支持同目录hard link。

预算覆盖新增元数据、读取／编码缓冲及已登记的Arc；不含allocator、stack、SDK内部、
GPU／驱动／RSS。typed glTF与renderer scratch尚未全面纳入，不能宣称整作业内存上限。
早期源码检查／fixture编译失败、磁盘空间不足及controller fixture索引错误均修正，
原始输出保留在 results.json；最终命令的成功记录不抹去这些失败。
