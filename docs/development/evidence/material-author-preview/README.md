# 基础 PBR 作者与 Draft 派生预览

基线 `40e6446e`。作者值仍由原 ProjectSession 管理；本段补基础参数的派生画面。

## 实现与资格

Inspector 提供完整作者版本和11个f64候选，区分 Author／Draft／Submitted。
Host 在同PR保存资源与已授权作者来源上建立一次资格；持续Update不读Project、
不重解析／hash／diff作者全文。完整 base Arc owner、Project／Asset／PR／作者版本／
saved root和session/view lease必须匹配，保存Alpha／双面／全部绑定不变、FULL纹理证明就绪。
改变依赖闭包的 detached clone，即使根材质Arc不变，也不能复用旧资格。

私有Studio材质槽只供派生渲染，不伪装成保存版本，不进入Catalog或Blob。
独立几何／地面／投影／model owner／primitive proof缓存与scalar uniform更新分离，
100次Update保持构建1次及几何／纹理／mips Arc复用。Active1仅指活动请求bundle，
不表示整个App只保留一份资源或GPU对象。

Cancel回Author，Apply后未保存画面保持Author，Save／项目重开保持参数；
隐藏Inspector取消Draft但active Material仍显示Author。资格／f32范围／渲染失败清图且保留作者原值。
纹理绑定、Alpha或双面作者修改需要正式作者依赖Loader，本段不会使用旧闭包冒充完整画面。
clean非PBR仍保留已有Saved预览。

## 验证

- 资格CPU3、Studio/cache CPU5、Inspector CPU8、Document来源状态CPU2通过。
- App material筛选26项通过／1个QA生成器ignored；real CellEditor.update/frame新增2项通过，
  含100次Draft零历史／资格不重建、Cancel、Confirm一次事务、Save、隐藏／关闭及项目重开。
- Root实际Metal最终1项通过：192px、固定RGBA8 pin，Draft与原图明显不同；
  Cancel PNG与原作者PNG逐字节相同，dirty Author PNG与Draft逐字节相同；
  geometry构建1次、proof/texel/mips共享、旧base／lease失效清图，Validation scope无错误。
- 新完整owner回归拒绝相等clone与换textures/current_versions/prepared/demand的clone，
  原Arc.clone通过；修后实际GPU同一用例复测通过。
- Native/default wasm编译与格式／diff检查通过；编译不是浏览器输入验收。

生成物：`/Volumes/App/codex/Cell-raytrace-qa/rt5/material-overlay` 和 `rt5/material-overlay-app`。
最终GPU日志 `gpu-owner-final-02.log`／证明 `gpu-owner-proof.json`；旧GPU修前和共享Sink过渡编译失败日志保留。
Native已补验：0.55→Draft0.12在固定viewport内改变142648像素，Cancel与原画面逐像素相同；
确认0.18并保存后Author画面保持。真实窗口发现底部说明沿旧值，已修并补真实Widget/frame回归；
新版二进制`5aac918e…`实窗0.72显示“临时参数草稿”，Cancel同步恢复0.18“作者参数”。
截图`native-label-fixed-draft.png`、`native-label-fixed-cancel.png`及`native-label-fixed-proof.json`
保留在上述目录。该二进制尚不含后来新增的original-writer恢复，不能代替其验收。
浏览器交互、HDR材质／环境消费与正式Texture作者依赖覆盖仍在后续阶段。

## 完整 Author 纹理来源前端

`4d769355` 增加明确 Saved／Author 的渲染输入。Author 仅由正式
`AuthorMaterialResourceSnapshot` 提供完整已确认作者闭包；私有视图不被标为保存版本。
真实材质的 Alpha、双面和七种用途绑定使用该闭包；原 Saved 参数覆盖仍保留原边界。
资格同时绑定完整 source key、整个 proof owner、资源 owner 及实时 session/view lease。
即使 key 和 resources Arc 相同，替换整个 proof 仍需重新授权与资格建立。

标量 Draft 要使用 Begin 时冻结的完整 key；当前 key 不能使旧 Draft 重新取得资格。
来源错误显式清图，不回退 Saved；没有 scalar overlay 时也检查实时 lease。
每帧只使用已解析 metadata 和 Arc，不读取、解析或 hash 作者全文。

最终唯一覆盖为旧 Saved 相关 21 项 CPU 加新 Author 3 项，合计24；实际 Metal 门禁1项，
重复复跑不累计。末次 CPU、Metal、wasm 与 Native App 兼容检查通过，8份源码 SHA 核实。
原始日志和 source manifest 在
`/Volumes/App/codex/Cell-raytrace-qa/rt5/material-author-preview-complete/`。

Apple M4／Metal，192×192：Saved 橙纹理切换到真实 Author 浮动蓝纹理，6256个像素变化；
Scalar Draft 变暗，Cancel 恢复 Author，原始 RGBA8 逐字节相同。错误整个 owner 或 lease
注销旧图，GPU validation scope 无错误。PNG 和 RGBA8 都是显示变换后的结果，不是线性 HDR。
这份夹具未隔离证明 Alpha 裁剪或双面背面视觉差异；它们进入既有材质／管线的源码链另核对。

本段未接 App 新来源读 lane、真实 GUI Texture 编辑或未确认纹理 Draft 依赖，
也没有新增 Web 运行验收。上述旧标量实窗记录不能替代完整 Author 纹理的 Host 验收。
