# 右键级联菜单跨留白回归

基线：`main@08a449fe`；2026-10-04。共享入口是 `eui::ContextMenu`，Scene 添加菜单、
Hierarchy、ProjectBrowser / ProjectExplorer 和 Blueprint 快捷菜单均复用它。

## 修复前实际重现

Cell Editor Web，IAB，`http://127.0.0.1:18104/`，1280×1000。
在隔离的 `ParametricWebQA` Scene 里：

1. 右键 `(550,565)` 打开添加菜单，父面板横向范围约550–730。
2. 移动至 Mesh 行 `(650,584)`，子面板展开于约730–905。
3. 移动至 `(727,584)` 并观察下一帧，子菜单立即消失。

位置在父菜单6px外边距内，未命中任何条目。旧代码把 `new_highlight=None` 当作切换条目，
立即清掉 submenu。真实浏览器截图在工具观察中可见，未归档为本地图片。

资源浏览器同样复现：右键 `(936,914)`，
悬停“创建” `(886,839)` 后，再移至父面板右侧留白 `(973,839)`，子菜单立即消失。
两个入口同属共享控件，未修改项目作品。

## 修复及验证

共享控件保留已经展开的owner，只有命中真正不同条目才切换子菜单；释放选择使用真实命中条目，
避免padding误选。多级菜单按实际可见面板递归路由，向左翻转后包围框空洞不吞掉祖先兄弟项。

- [旧实现相同输入](before-fix.log)：新增5项中2通过、3失败；三项是跨padding、递归padding及多级翻转命中。
- [修复后ContextMenu回归](after-fix.log)：9通过，包括5项新增；从真实UiInputCollector进入UiRuntime。
- [Hierarchy调用方](hierarchy-tests.log)：3通过。
- [ProjectBrowser调用方](project-browser-tests.log)：32通过。
- [最终Trunk Web构建](web-build.log)：exit0，使用锁定依赖和匹配的wasm-bindgen 0.2.128；
  [最终Wasm产物SHA256](web-build-artifact.json)记录文件身份。
- [原生应用构建/QA包](native-package.log)：exit0，更新`target/qa/scene-parametric/Cell Editor.app`。
- [格式](fmt.log)、[文档](docs.log)与`diff --check`通过。

最终Web重新加载：`ready=true, stage=ready, error=null`。同一个Scene与同坐标操作：
Mesh `(650,584)`→留白 `(727,584)` 后子菜单保持展开；继续点击Cube `(810,614)`，
创建“方盒 01”并自动选中、显示CubeMesh Inspector（2×2×2m）、正式灰色PBR与Gizmo。
资源浏览器“创建” `(886,839)`→留白 `(973,839)` 同样保持展开；外部点击关闭。
新版默认工作室照明实际可见各个面的明暗差异，未增加作者灯。
保存Scene完成，底部显示已保存，Grid仍回显12m。本轮保留隔离QA项目及其新增测试Cube，没有改用户工作项目。浏览器截图为工具观察，未归档文件。临时视口已reset，临时页面关闭，HTTP测试进程停止。
原生 CUA 窗口连接超时，不能将浏览器结果写成 Native 人工验收。
