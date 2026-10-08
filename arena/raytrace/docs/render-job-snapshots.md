# 可回放渲染作业快照

RT2 的配方导出是派生作业快照，供 Native 工作台与无窗口 CLI 交换同一份冻结输入。
它不是 Project 资产，不提供作品保存、Undo/Redo、材质作者编辑或 ProjectSession 旁路。
项目内 RenderRecipe 资产与 Command 接入由 RT5 继续完成。

## 格式与所有权

独立 envelope 必填 `format_generation: "cell-baseline-1"`、
`schema_id: "cell.render_job_snapshot"`、`schema_version: 1`。文件最多256 KiB，未知字段、
重复对象键（包含转义后的相同拼写）、缺失字段、其他基线／身份／版本均拒绝；不补旧值或
尝试历史解析器。已经登记到[当前格式目录](../../../docs/architecture/format-baseline-registry.json)。

`cell_3d::render_recipe::RenderRecipeParameters`只有纯参数，不带文件头、locator、GPU或项目IO。
Host持有来源凭据、格式身份与文件操作；`render::PreparedScene::render_input_digest`只提供
实际base GPU输入的稳定小端SHA-256。名称、诊断、容量和临时UUID不进入输入摘要。
格式检查仅显式包含登记的Arena owner／codec helper，其余实验输出仍不自动成为正式格式。

| envelope字段 | 冻结内容与校验 |
| --- | --- |
| model | Cornell／材质球的fixture身份，或自包含GLB：实际原字节长度／摘要、转换结果摘要、导入profile、512／1K／2K／原图纹理档位、3个转换工具摘要、选中源Scene与import snapshot摘要 |
| environment | 来源默认环境、明确关闭，或实际读取HDR/EXR的locator、长度、原字节摘要及解码profile |
| camera_selection | fit／custom或属于该GLB与Scene的完整源camera key＋node；实际pose始终由parameters提供，回放不重新fit |
| parameters | 相机rebase frame、projection／aspect／near／far；seed、独立bounce预算、roulette、环境参数、diagnostic／背景；尺寸、SPP、batch、曝光、降噪；完整Stage／Studio、接地背景参数与临时材质覆盖 |
| base_prepared_input_sha256 | 原始派生PreparedScene buffers与uniforms摘要；材质queue patch另外保存，并校验重复／范围和实际材质数量 |
| renderer | 具体算法／ABI profile及实际trace／resolve shader摘要；不匹配明确拒绝，不自动用新算法替换 |

相机原点使用三个16位小写十六进制IEEE-754词（`origin_f64_bits`），避免JSON／JavaScript数值
往返丢失大世界f64精度。相对position／target／up保留原f32。相同原点保留原pose位模式；
需要重定位时先以f64计算 `old_origin - new_origin` 再转f32，保持投影与裁剪，不重新拟合。
Stage／Studio preset修改后保存其完整自定义内容；回放不重新套默认预设。可空参数显式写null。

原GLB、转换结果和工具摘要在实际加载时记录；`FrozenModel.bytes`是转换后GLB，不冒充原文件。
环境摘要来自原HDR/EXR读取缓冲，不冒充解码后RGB。此profile禁止外链／data URI，依赖闭包
显式为空；外链glTF尚未支持，不能只核对根文件后静默加载额外来源。

## GUI与CLI

Native“输出”页中的“导出配方快照”冻结当前已应用来源与完整请求参数。加载／待选择／未应用
材质变更时拒绝导出；捕获后再开始worker哈希与文件选择。之后的导航和来源选择不能修改该
捕获。导航中的低分辨率／低bounce preview不会替代请求的完整输出参数。

```bash
# 首次渲染同时写一份新作业快照
cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin headless -- \
  --scene materials --size 256 --spp 16 --seed 11 --denoise false \
  --write-recipe captures/materials-recipe.json --out captures/materials-first.png

# 来源核对、重新准备、摘要核对后应用已保存pose与覆盖，再运行
cargo run --locked --manifest-path arena/raytrace/Cargo.toml --bin headless -- \
  --recipe captures/materials-recipe.json --out captures/materials-replay.png
```

`--recipe`只能与输出位置、timeout、`--capture-npy`、`--capture-filtered-npy`及`--write-recipe`组合，不混入当前seed／
相机／光照等参数。源camera与所选Scene仍核对完整身份；最终以快照actual pose运行。
相对locator相对快照所在目录解析；正常GUI／CLI导出使用实际读取的canonical绝对路径。
重导出保留自定义Stage／Studio、材质覆盖、环境与相机选择，更新实际rebase frame。

`output.denoise`明确保存 `off`、`oidn`或 `oidn_prefiltered`。GUI预滤波默认关闭；CLI通过
`--denoise true --denoise-prefilter true`选择第三种模式。旧二进制拒绝未知枚举值，当前的普通OIDN模式保持原义。
filtered NPY导出要求开启降噪，保存实际过滤后线性beauty；alpha、原始guides和receiver统计保持。
它不是SDK内部预滤波guide的导出，不改变来源或Project作者资产。

快照与PNG输出均写到同目录独占临时文件，完整编码、sync后用hard link发布到新目标。
既有文件一律不覆盖；应选择新文件名。平台／文件系统不支持该操作时明确失败。
清理失败且目标已发布时明确报告“不要重试发布”，不把未知结果当作未写入。NPY仍要求新目录。
这是派生文件的发布，不是Project持久事务或bake资产发布。

## 验证边界

[RT2d证据](../../../docs/development/evidence/pathtrace-rt2d-2026-10-06/README.md)分别记录：
共享DTO／摘要／codec CPU回归、实际Metal快照往返、controller捕获与重开后的图像比较、
source Scene／camera／HDR与来源变更拒绝。无Window运行不能证明Native按钮实际交互或视觉。
桌面锁屏仍阻止本轮GUI验收；浏览器宿主也未接入。首次schema存在不表示RT2全部完成，
接地天空盒已在RT2e接入，shadow catcher继续，RT3以上按实施计划推进。

新元数据、编码Vec和文件读取先准入CPU预算，原始reader Value独立登记；typed参数借用已准入
Value解码。PreparedScene由原owner保活，不深复制。这个口径排除allocator、stack、FileDialog、
编解码库内部和GPU／driver；原有typed glTF及renderer scratch尚未全面纳入，不能宣称RSS上限。


RT3c的renderer profile为`cell-pathtrace-lambert-ggx-vndf-primary-mips-float-guides-compact4-v1`，
prepared profile为`cell-pathtrace-compact4-mips-input-v1`。完整链、用途派生与primary采样改变实际输入，
RT3b及更早快照明确拒绝；重新导出必须来自当前完整请求，不按旧profile静默回放。

## 纹理质量限定

GLB receipt仅接受`512/1024/2048/0`；回放将真实档位传给载入请求，不回退512。
当前`gltf-prep-v4`包含IOR／Specular扩展原始JSON校验、精确因子／TextureInfo恢复、8bit缩图准入与完整mip预算；旧profile或工具摘要改变均明确拒绝。
从512切到更高档重新读取原始GLB；不能扩大已缩小的Frozen字节。
