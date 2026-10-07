# Material 纹理绑定作者后端

基线 `8ee27443`；四个 Material 操作仍由唯一 resource3d Adapter 与 ProjectSession 执行。
本阶段新增三个纹理操作，不包含纹理 GUI 或 HDR 格式。

## 实现

Add 严格不接受客户端 ID，Project 在 prepare 的克隆 ID generator 上分配 nonce；
可信 action context 带真实 Project／Asset／Catalog kind、冻结项目版本和下一提交版本。
领域生成完整作用域 LocalId（119 ASCII 字节）。作者 revision 可随 Undo 回退，不能替代该身份合同。
prepare／Applied Diff 返回新 ID，丢弃计划不写；旧编号不能通过 raw Add 参数重新分配。
Set 保留完整 ID、用途与数组顺序；Remove 删除完整目标。五种用途、UV、transform、sampler、
显式 current／pin 与嵌套命名均严格校验。请求仍受 16KiB／128节点／4层／32数字预算约束。

Texture 来源使用既有 Project descriptor resolver，检查 asset.view、Catalog kind、pin 归属、
CAS 长度／摘要和实际 Texture 描述。Material-only 关系 hook 保留既有 opt-in 默认行为，
其它 3D 种类不因此作为关系根新增读取。保存、重开及 Undo／Redo继续通过原关系屏障。
完整 binding 节点、所属关系、真实 Texture／Revision 关系与有序 ID 列表进入正反 Diff。

## 验证

- scene_editor 按 suite 累计 194 项独立测试通过；旧 schema=1 断言失败后改为完整四操作名集合，
  修正的 resource_import 15 项及首轮尚未运行的其余 21 项通过。原失败日志保留。
- 最终 Material 项目集成 3 项通过：真实 staged Texture、五用途 Add、Diff、丢弃／冲突、
  Set／Remove、no-op、删除后／Undo分支／保存重开身份不复用、删除保护、只读权限。
- 固定旧 pin 在 current 正文无效时仍读取精确有效描述；伪 Texture 正文与错误 pin 归属拒绝。
- Project lib 154 项通过，含上下文身份／overflow／默认 source-aware 行为与 kind 选择回归。
- scene_editor 与 Project wasm32 编译通过；格式／diff 检查通过。

原始证据：`/Volumes/App/codex/Cell-raytrace-qa/rt5/material-textures`，Project hook 检查位于
`/Volumes/App/codex/Cell-raytrace-qa/rt5/project-action-context`。无需 GUI 或隐藏窗口即可使用该共享操作。
未验收纹理 GUI、浏览器输入／WebGPU、HDR 像素或高级 PBR，不以本阶段关闭这些条目。
