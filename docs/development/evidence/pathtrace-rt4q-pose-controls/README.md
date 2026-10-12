# RT4q 实例姿态预览

基线 `578e9c7e`；实验中的临时预览，不修改源资产或 Project 作者正文。

## 实现

来源 worker 一次冻结 post-stage 原始 f64 矩阵，共享 PreparedScene 几何与纹理。
冻结矩阵、共享头、256 项状态、候选和取消票据按原 CPU ledger 准入。
GUI 数字序号选择实例，本地 TRS 通过 `baseWorld * T * Rz * Ry * Rx * S` 形成绝对姿态。
字段只更新 Draft；应用一次冻结请求，单 worker 合并为最新待处理确认。
取消保留已确认姿态，恢复操作明确回到基底。过期来源／Job／设备／票据不应用。

非基底只开放光追；基底恢复完成且完整图像发布后开放光栅与分屏。
导出拒绝未确认 Draft、准备 worker 或未完成 refit，已确认姿态使用 RT4p 的独立配方。
ABI／质量替换后重排同一候选，不把未应用候选声明为已发布结果。

## 验证

- 冻结来源 5 项、共同姿态准备 8 项 CPU 回归通过，覆盖预算峰值与逐检查点取消退款。
- 控制器 3 项 CPU 回归通过：来源事件、原矩阵／shear、Draft 与相同值输入。
- Arena 最终 CPU 全包 152 项通过、15 项 GPU 用例保持显式 ignored。
- 实际 Apple M4 / Metal 控制器 1 项通过：连续确认合并、取消、配方严格回放、
  Compact4／Extended8 重建、恢复原图、验证 scope 无错误。
- Native 实窗输入平移 0.6m 与 X 缩放 -0.7：Draft 不改画面，确认后改变后排球体；
  再编辑并取消恢复 0.6／-0.7。零缩放明确拒绝并保留原已确认图像。
- 实窗导出 256²、64 SPP 原始 PNG 与 pose 配方；CLI 严格回放两文件逐字节一致。
- 实窗恢复全部并等待完成后，可选择同镜头分屏。
- Native 二进制与 wasm32 编译通过；wasm 不是浏览器交互验收。
- 最终审查补修自动姿态重放尊重 Cancel，新增 ABI→Cancel→多次 pump→Reset 的实际 GPU 回归通过；
  稀疏条目改为原地排序，移除未准入的排序临时缓冲。Native 输入证据采自该窄修复前，取消顺序由最终 GPU 回归验证。

生成物与原始日志：`/Volumes/App/codex/Cell-raytrace-qa/rt4q`，包含
`native-draft.png`、`native-applied.png`、`native-restored-split.png`、
`native-replay-proof.json`、CPU／GPU／CLI 日志。初包 shell launcher 未启动；改为实际 Mach-O 后运行。
首个 CPU 命令误用主 workspace 包名及首个 CLI 错误 flag 保留失败日志，修正命令后通过。
保存面板返回时一次 CUA pipe 错误；实际文件与随后窗口成功状态均已复核，不重复写入。

## 限制

本段不提供正式作品 TRS Command、任意删除／创建、refit 自动质量门禁或性能采用结论。
源顺序只是此冻结来源的预览标识，不能当作持久对象身份。
姿态配方有严格基础／有效摘要；源文件变化拒绝旧配方，不自动替换作者资产。
