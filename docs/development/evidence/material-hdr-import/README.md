# HDR 来源档案、正式导入与派生显示

基线 `8efd8f10`。本阶段沿现有 ImportRecord、Project staging、Command 和图片视图接入。
HDR 环境引用与正式 RenderRecipe 资产另阶段实施。

## 作者与来源边界

`hdr.texture.v1` 使用唯一真实来源文件、`file/<root_name>` locator 和一个精确固定版本的
Texture 根目标；`selected_scene` 必须显式为 null。glTF 的数字场景、既有 profile 和
严格校验保持，四个 profile 的 Record／Draft 共八份原 JSON SHA 回归相同。
来源块、SHA、长度和顺序保留，Record 选中时复制 Texture 与来源；单选 Texture 不反向复制档案。

公开 `ProjectHdrTextureImport` 冻结目录、两个路径、来源身份和 ProjectRevision，
共享 Sink 转换及准备同一候选图，调用方 apply 一次。准备、取消不增加作者历史。
App 菜单与无窗口调用复用入口，命名一次，版本变化拒绝；迟到确定 Applied 仍消费。
未知结果保留原 Session、job、command、路径及版本，禁止自动重放或取消。
第三轮补全显式核实、原 writer 恢复和只读恢复查看；源审 R1/R2/R3 已关闭。
部分发布的 `Rejected + RecoveryRequired` 保持 Unknown。原 writer 恢复仅故障、原 PR、
无 dirty 数据且租约健康时执行；成功重置已保存 Undo/Redo 的影响在菜单明示，
不重放导入、不取消已消费 seal。缺输出只能经原 opaque run 的完整原 Head／settled intent
证明返回 true 后退休；发布后 Undo／Head 前进不能据此猜未发布。

## 显示边界

规范 RGBA16Float 和来源 SHA 不改变；派生 RGBA8 采用明确 `reinhard-srgb-v1`、0 EV。
显示的 Asset／Revision 是来源信息，实际读取仍经权限、版本、块长度和摘要校验。
读前计来源容器、元数据、解码、RGBA8、缩放与 Arc 转换峰值；读后复核实际容量，
保持原 256 MiB／64M 像素限制。helper 不宣称覆盖任意调用方分配或进程 RSS。

## 验证

| 层级 | 已有证据 |
| --- | --- |
| Record 与旧 JSON | core 21、HDR codec 16、真实 Project Record 2 通过 |
| 正式桥 | 4 通过；旧 GLB 13／static glTF 7 通过 |
| App | 最终 HDR 17 通过；其中权限、dirty 两项强化后定向复跑各 1；旧 Image 11 通过 |
| 显示纯 helper | CPU 46（新增 7／原 39）通过 |
| 编译 | scene／App／helper wasm 与 Native pathtrace 通过 |
| Native 实窗 | 初版菜单/显示/保存重开通过；第三轮普通菜单新导入与显示通过，故障菜单回归另列 |
| 浏览器 | 格式 10／codec 16／显示 7，共 33 项在已运行 Chrome 实际通过；不是 WebGPU 或 App GUI 验收 |

生成物位于 `/Volumes/App/codex/Cell-raytrace-qa/rt5` 下 `hdr-record`、
`hdr-import-bridge`、`hdr-import-app` 和 `hdr-display`。Native 冻结二进制 SHA 为
`eecddb99f15ece5a60abee1be4f70aceae3f434be971bb43db241d948de6abea`。
61B 确定 RGBE 样本来源 SHA 为
`bb644418e37807f1f3b0b7d3f3cc5fa86b99047be0f27abaa24fa193ee9b22c6`，
实际导入 2×2、32B 半浮点纹理。`native-proof.json` 核对重开前后 Texture、Record 和
材质文件 SHA 相同；图片 `native-hdr-imported.png`、`native-hdr-reopened.png` 保留。

浏览器自动启动的原失败未删除：ChromeDriver session 超时、零测试。替代的正式 serve 页面
经既有 Chrome 新任务标签运行纯 CPU 测试，未改 sandbox 或浏览器设置。
`browser-tools/hdr-browser-summary-01.json` 保存三组 wasm、DOM 和截图摘要；测试标签与服务器已清理。
第三轮冻结二进制为 `5cea0c6a1bf6419584a56544952bd0000090f6365adc8c3502e1448349529453`。
新 `native-third-proof.json` 和截图核对根目录新 Asset `71b199bf…`、Revision `28182229…`；
不像旧 eecddb／5aac 图一样复用初次导入身份。Core `0ac12faa` 使用真实 CrashStorage
before-HEAD Applying 验证恢复，App 故障回调注入测试验证菜单、权限、回执与后续核实，
不能把两层拼成一次真实 App 存储故障窗口验收。
原 1024 span 限制小于合法公开导入配置已修：按原请求 max_output_blocks 核实，
真实 16B 分块且 >1024 source spans 的发布／lost reply／核实通过；128MiB累计读、
64MiB来源、4MiB单 role 额度保持。新操作不支持的 Web/Remote provider 明确拒绝。
HDR 作为材质／环境参与渲染、正式配方、纹理 Inspector 和高级 PBR 继续实施。
