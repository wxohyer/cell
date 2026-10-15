# M4D4A 公开构造参数：实际来源、持久归一与修复

2026-10-15。基线 `bbc3e3c4cba89b30a20fab030decfb8a92900bc7`。本阶段接通公开 UI
constructor 的正式 Command、实际声明来源及保存不变量；不声明函数节点 Inspector 或
窗口验收已完成。来源与命令日志见[manifest](manifest.json)，最终源码见[source-sha256](source-sha256.json)。

## 行为

非 Null constructor 写入保留实际授权 descriptors，由真实 UI 端点解析 Inline/Shared
Definition，重建 actual endpoint、Project、code owner 与完整公开 ABI。查询同样使用
`public_interface_signature_with_source`；转发库类型的 reference_owner 保留实际 Origin，
不会被 Forwarder 或 UI 端点取代。caller 的缓存签名只有比较用途，不成为来源权威。

库类型候选沿同一 AuthorValue/实际 Definition 完整验证再归一，持久化 binary32 舍入与
Number/Color/Vector 正零，保留有限 HDR 和负分量。relations/save/reopen/paste/正文替换
复用 Definition 原有借用 walker 的显式 canonical policy，拒绝未规范候选；无深 clone 或
平行类型匹配器。普通 Definition 验证仍走原 policy。

Null reset 匹配完整原 member identity，不能只凭 ExportId 删除 foreign Definition 的值。
修复来源发现只临时去掉本次 export 的旧覆盖；rebind 的临时图替换资源、清覆盖并保留
instance ID，不分配作者身份、不产生 Diff/历史。Project 在授权后通过纯
supports_incremental_action 决定是否打开增量正文；这些 UI 组合动作直接走原 byte
fallback，避免先检验它要修复的旧 cold/warm 缓存。正式 reducer 继续使用原 bytes、原
revision，完整候选的来源与关系门不放宽。

UI JSON 只读投影原先把整数全部转 f64，会把 MAX 与 MAX−1 的实际修改压成相同语义值。
现在 signed i64 保留 SemanticValue::Integer，浮点继续 Number；持久 codec 不变，完整 Diff
精确描述修改。16 KiB 查询省略与完整作者 Diff 分列，不把省略占位当作作者正文。

## 实际验证

| 门 | 结果 |
| --- | --- |
| 真实 Session 五组，Native 默认 | 5通过/0失败/0ignored |
| 同五组，Native memory-first | 5通过/0失败/0ignored |
| 同五组，实际 Chrome memory-first | 5通过/0失败/0ignored |
| 独立 ImportedLibraryType 转发根 | Native1/实际Chrome1，通过，均启用 memory-first |
| Definition 相关 all-targets | 107通过/0失败/0ignored |
| UI 原有 lib，integer 修正后 | 91通过/0失败/0ignored，memory-first |
| Project 历史正文 | 2通过/0失败/0ignored，memory-first |
| 原有 UI constructor 同源/Kind 门 | 1通过/0失败/0ignored |
| 共享 App | wasm all-targets 检查通过 |
| 基础门 | LFS/环境、锁定依赖、fmt、docs、格式基线、diff检查通过 |

五组包含 Record/List/Enum × Inline/Shared 六种真实 Session 路径，真实 query 的 code owner、
HDR/负分量、完整 scope/outer import/late member 拒绝、精确 i64 MAX→MAX−1 的完整 Diff 和
新 Session 重开、无 source 非 Null 拒绝、foreign Definition Null 拒绝、非规范 paste/整正文
替换原子拒绝。实际 query 限额保持 16 KiB；所有实际修改仍有完整 Diff。

默认 durable 模式明确拒绝制造悬空 constructor，保留正文和历史；memory-first 两平台
显式断言 source export 真正退役，再用原 cached member 通过 accept_in_session 修复、一次
确认 seq/history 前进后 SaveAll。保存本身的正式历史边独立计算，未用保存后的计数冒充
一次确认。独立转发回归使用实际 Origin 查询签名建立真实 InterfaceImport/slot resource，
不通过改 root 标签伪造 Imported 来源。

## 证据时序与限制

最初 fixture 重复提交已 clean 正文、将截断 query 与完整 Diff 比较、将确认历史断言放在
保存之后，均保留原失败日志，修正 fixture/断言后完成同源复跑，没有放宽生产门。
Project 的一次 incremental 名称筛选实际为 0 test，不计作通过项；最终历史正文2项单列。
格式登记只跟随实际 serializer 所属函数移动及删去已消失的重复投影，不新增协议或版本。
wasm32 测试仅为 ui_editor 继承已有 workspace wasm-bindgen-test，Cargo.lock 只加该本地依赖边。

这些是真实 ProjectSession/MemoryStorage 的无窗口 Command 与新 Session 重开，不执行 guest，
也不等同 Native 文件系统或 GUI 冷重开。实际函数 Inspector、Native/Web 作者操作/运行与磁盘
冷重开继续 M4D4B；最终发行、离线、故障、性能和历史完整 App 门继续 M5。
