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
独立Native包与二进制已生成；Mac锁屏，真实键盘／窗口Save-Reopen重复仍待解锁，未称通过。
浏览器交互、HDR材质／环境消费与正式Texture作者依赖覆盖仍在后续阶段。
