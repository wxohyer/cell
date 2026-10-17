# M4D1 单作者值与窄library codec验收

日期2026-10-15，基线 `2bda292534243d6d44342dc627cda8e88e53b23b`。
库port/parameter default与作品input/parameter override只保存Definition AuthorValue，
没有新增平行正文。scalar/buffer执行器沿原ScalarValue接口，通过明确adapter消费。
typed默认仍先完整tuple验证与预算，后复制；编译器、Inspector、语义Diff和确认回放
同步消费新作者值，保留原primitive操作与字节。

## 通过门

| 门 | 结果 |
| --- | --- |
| 相关包all-targets | Core204、Definition93、Editor默认230、Frontend272/2既有跳过、SDK65、Macro9、Wasm53、Runtime193；合计1119通过/0失败 |
| 实际作者feature | Editor memory-first-authoring 255通过/0失败/3既有跳过，单独保留不与默认重复相加 |
| 文档示例 | Core7、Editor2通过；其余所测包无Doc test |
| codec同体 | Native16与实际Chrome16通过，无ignored/filtered |
| 真Native App | 冻结旧typed包7、原scalar9、冻结旧buffer包9、run_compile14通过 |
| 编译 | workspace all-targets、App wasm all-targets通过 |
| 基础检查 | fmt、docs、format登记、依赖与diff检查通过 |

codec逐字对照原ScalarValue，包括i64 MIN/MAX、超JS安全整数、Unicode、Number与负零。
每层Integer仍为canonical decimal string；ordinary AuthorValue仍使用原numeric编码。
Record/List/Enum、完整稳定ID和库作者类型地址回转、null/unknown/duplicate/foreign shape、
运行引用、分量宽度与f32溢出均有合法/拒绝对照。

解析先由caller限制encoded bytes，再用根syntax预算限制16MiB、syntax depth128、
nodes131072、string64KiB/key128、map256/list4096。按node费用allocation门可能先触发。
种类位于末尾的大量empty collection也受控拒绝；合法List4096、String64KiB、fields/
overrides256可过。严格nominal visitor不忽略尾项。每个外部入口先BoundedOwned，
私有nested DTO消费同一已准入树，避免逐子树重复构造syntax预算。

原typed guest `914eaaa0311a96c8f53397fb85efbd84cb349898484c7cfb28c5af78ef585470`、
package `568d513b9ea4ff8b2fef021a493bd4bd4df530ae2db955f618825447eafb79af` 在新模型
通过正式catalog/compiler/Runtime/App/Wasmtime链，证明旧冻结合同与执行不被字段切换破坏。
完整回执与原始路径、SHA见 [manifest](manifest.json)；本提交源码见
[source-sha256](source-sha256.json)。所有生成物在 `/Volumes/App/codex/cell/blueprint-function-library/m4d`。

## 限制与继续工作

compounddefault/parameter/override仍由现合同门拒绝，codec支持不等于作者可执行。
StaticAuthorValue、完整库上下文的复合校验、参数名义类型闭包、编译与原VM捕获、
正式Command/Draft/Inspector及source-aware公开constructor持久归一继续在M4D后续。
本阶段没有新的GUI author/run/save/冷重开，M5完整App门与发行/故障/性能亦未完成。
各审计报告保留自己的基线和开发历史；最终源码hash与Root最后日志分别归档。

首次codec测试的format转义/stable-key fixture错误、编译迁移中的旧ScalarValue调用方
错误均保留在生成物目录。根generic Guard方案编译递归失败后改为有界syntax tree；
nominal尾项和预算系数问题在正式双端合法/超限对照中闭合。未通过修改Golden消除差异。
