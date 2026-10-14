# M4D2 复合默认值、参数与同源SDK/guest验收

日期2026-10-15。基线 `c2ef67e5a9722fa60743ef62dbaaab46ccb147b6`。
这是SDK/静态记录/隔离guest边界，Core/App/Editor作者闭环继续后续M4D。

## 结果

LibrarySpec实际类型声明是唯一上下文；默认与参数沿同一AuthorValue，borrowed全值验证和
预算成功后才复制，整库验证后才归一任何成员。参数专用Named同样进入digest与闭包校验。
StaticAuthorValue用稳定key而非来源/自由IDs，Native、macro、typed raw派生同样的成员身份。
default_value只接受显式常量路径，与default互斥，输出/表达式/legacy profile拒绝。

const检查覆盖Native非guest的完整库、unused成员numeric/List容量、所有默认tuple及深度/
nodes/text/copy预算。raw保持primitive旧tags，新增compound种类在分配前扣单值1MiB/
16384节点、累计16MiB/131072节点，按实际库完整声明归一。运行绑定和Source不由候选授予。
Native/Guest六种注册在clone Spec前做完整metadata/default预检；预算类别不被改为普通合同错误。

| 门 | 实际结果 |
| --- | --- |
| 相关all-targets | Definition99、SDK87、Macro9、Wasm53；248通过/0失败/0ignored |
| Definition复合值专项 | Native6/实际Chrome6，完整形状/numeric/错误来源/聚合预算/失败不改候选 |
| SDK复合default/parameter | Native6/实际Chrome6，完整Wire、覆盖优先、body前失败、两份复制费用及digest |
| 静态宏/default | Native5/实际Chrome4；第五项读取编译raw，只在Native提供相应API |
| 注册/稀疏map/raw预算 | Native10/实际Chrome10，六种public注册各有合法控制，共72次非法注册/宿主 |
| 私有复制计数 | 迟Missing与低额度0clone，完整prepare1clone；原String迟Missing回归仍通过 |
| 实际consumer编译 | SDK改名/Prelude与assert遮蔽/default path合法；default重复/foreign/range、unused List0/4097/错误numeric及非法选项拒绝 |
| 实际guest双宿主 | 同一最终封口WASM，Native Wasmtime/真实Chrome Worker各9向量+10warm通过 |
| 编译与基础门 | workspace all-targets、App wasm all-targets、fmt/docs/依赖/格式检查通过 |

各专项报告保留自身开发采样；最后源码与命令证据分别见
[source-sha256](source-sha256.json)与[manifest](manifest.json)。同组重复不在表中相加成unique测试数。
Chrome WBT日志必须包含实际browser启动与非零执行数，Native-only raw读取未算Chrome通过。

## 最终真实guest

模块SHA256 `de00507f92bc471fb43f21ff60a5aed5ca37d9848b5abfde2f819abded81f03c`，
封包SHA256 `b8cc6eeec859617060b094dd51e4dc2de36f04c8d733bd75797c85044858e91b`。
`author_demo`使用完整Samples默认与Settings复合parameter；同一Rust算法验证f32/正零、
HDR Color有限值、Vector、Enum、中文caption、i64 MAX、显式参数覆盖与业务范围失败。
Native/Web完整报告均保留module digest与逐向量结果，最后staging/transport归零。

![实际Chrome最终封口版本](web-author-frozen-final.png)

此前86eb封口及6b359未封口为开发候选，不作最终模块。首轮native plan未填digest、seal
输出路径已存在、编译拒绝测试的诊断措辞不匹配均保留原日志，修配方/fixture后完成最后
封口复跑。没有覆盖CLI的no-clobber保护，也没有放宽原golden或静态/运行规则。

## 继续门与限制

SDK GuestLibrary body/WBT不等于隔离guest；两者均已单列。此阶段没有实际Editor新增作者
节点/Inspector确认/保存冷重开，不能以浏览器探针替代产品GUI。Core编译parameter、Runtime
原ticket参数投影、owner-aware作者override与public constructor持久归一继续M4D。
M5精确发行/离线/故障恢复/性能/完整App门仍未完成。10warm只是当前路径观测，不是发行性能结论。

所有可控生成物在 `/Volumes/App/codex/cell/blueprint-function-library/m4d/d2`；本轮仅向SDK
wasm32测试继承已有workspace wasm-bindgen-test，锁文件只增加该本地包依赖边，没有升级版本。
