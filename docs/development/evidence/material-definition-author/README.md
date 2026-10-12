# 完整材质定义与作者表单

后端 `fccf688c`、表单 `0a5f730a` 已提交；
[操作合同](../../../architecture/material-authoring-actions.md) 与
[表单合同](../../../../frontend/asset_preview/docs/material-definition-inspector.md)。

## 一次确认完整定义

`material.definition_set` 复用原 Project Command。完整候选包含基础 PBR、IOR／镜面、
Alpha、双面和最多七个纹理用途。保留绑定必须是基线中真实 ID，保持用途和相对顺序；
新项不接收客户端持久 ID，由 Project 事务 nonce 与用途派生新身份。
整个候选及精确／浮动引用统一授权和验证，产生完整正反 Diff、Undo／Redo。
无变化不产生事务，原基础参数／扩展／逐绑定操作继续保留。

请求在解析来源前预检512节点、7层、128数值及16KiB编码预算；旧操作仍用原较小预算。
Native真实Project8项、同8项memory-first配置及纯reducer13项通过，wasm检查通过；
配置重复不累计独立用例。七用途、一条历史、身份／顺序／用途拒绝、权限、固定pin、取消、
保存和只读重开有无窗口证据。

## 完整表单与临时状态

`MaterialDefinitionInspector` 与原基础 Inspector 是可选实例，实际界面只挂一套 rows。
完整 baseline 含版本、cursor、saved／dirty、一次读回指纹、view lease及选项代次。
像素 proof 不可用时仍允许合法作者编辑；每帧不重解析或 hash 作者全文。
一个完整 Definition Draft 由应用按钮一次确认。Unknown 保留已提交请求，禁止重试及取消。

基础参数单独变化可使用已有即时标量预览；其它参数或混合变化明确保留已确认 Author 画面，
应用后更新。尚未实现的新纹理即时 Draft 依赖闭包不由这份表单伪造。
最终CPU14项与wasm通过；原8项、Base Unknown1项、Full5项分列。

## 整合与生成物

源文件SHA及只读审查保留在：

- `/Volumes/App/codex/Cell-raytrace-qa/rt5/material-definition-author/`
- `/Volumes/App/codex/Cell-raytrace-qa/rt5/material-full-inspector/`

这些证据不代替实际CellEditor完整表单、异步队列基线、原Session回执、真实键鼠操作、
GPU及Native/Web保存重开。Host接线与新纹理Draft实时资格继续推进。
