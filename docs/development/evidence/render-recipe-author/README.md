# RenderRecipe 作者表单与固定相机验收

本记录区分前端表单、Host 作者接线、相机数学与实际渲染。正式作者结构及单事务
操作见 [进度](../../path-tracing-implementation-progress-2026-10-05.md)；
[前端合同](../../../../frontend/asset_preview/docs/render-recipe-authoring.md)。

## 已提交前端

`7c055592` 使用一份完整 Definition Draft，确认一次 `render_recipe.definition_set`；
候选 generation、输入租约及显式重读均有回归。13 个 Recipe 用例和独立 facade 用例通过，
Native 与 feature-off wasm 编译通过。完整五组设置保留，控件不成为作者权威。

## 固定相机

`00da8bb4` 与 `4c874b00` 保留 f64 原点位值和相对 f32 眼位，无自动取景；
显式宽高比优先，采用 WebGPU 0–1 深度。投影系数以 f64 计算，再检查非零且可表示的
f32 系数。近裁面为零、无穷正交远裁面或不可表示系数返回 Unsupported，作者值不变。
四项 CPU 数学回归与 wasm 编译通过；尚未以实际 GPU 深度或窗口画面替代数学结论。

## Host 实窗检查点

2026-10-08 使用冻结作者接线检查点，二进制 SHA-256：
`85e0e7873531b8a7525983edc11eb92d822f3c26d17d916addf82bfd024b023e`。

通过普通 File 菜单创建独立项目及 `.cellrenderrecipe`，打开文档，曝光草稿 `1.25`，
取消返回 `0`，再确认 `0.75`。等待确认回执后保存；正常退出应用、重新打开项目及配方，
窗口与磁盘正文都读回 `0.75`。通过普通 GLB 菜单导入共用材质球，模型列表出现
`AuxScene`；选择、确认、等待回执后保存，正文保留实际 Model 的精确 Revision pin。
单事务次数由另行 CPU 用例验证，不从窗口截图推断。

检查点显示“模型与环境预览尚未接入冻结资源消费者”，空视口未当作渲染通过。
误显示 Blueprint 侧栏和展开下拉时错误提示已发现，后续源码修复与最终包复验另记。
HDR 文件选择阶段被锁屏挡住，尚未完成此项目的环境来源实窗验收。
未知发布结果核实与实际 Model/HDR GPU 预览仍在接线。

## 生成物

全部原始日志、检查点包、项目及截图在 `/Volumes/App/codex/Cell-raytrace-qa/rt5/`：

- `render-recipe-frontend/`：13 项最终前端回归、候选 generation 和只读审查。
- `recipe-camera/`：`tests-numeric-02.log` 四项通过，`wasm-numeric.log` 编译通过；
  首次误用失效构建缓存路径的原始失败日志保留。
- `render-recipe-app/`：作者 Host 五项 CPU 回归、Native/wasm 编译，
  `native-author-{draft,saved,reopened}.png` 与 `native-author-proof.json`。

这些生成物不是版本控制的作品正文；检查点不表示整个 RT5 或 RT6–RT9 已完成。
