# Transform Inspector 紧凑布局验收

以用户参考图和当前 Workbench 为基准，保留实际编辑命令路径。
下图来自完整 Cell Editor 的 Apple M4 / Metal 绘制，直接裁剪，无重新绘制或模拟数据。

![Transform 面板](transform-panel.png)

## 界面与行为

- Transform 折叠组包含位置、旋转、缩放三行；XYZ 在数值框内着色，三框等宽拉伸。
- 整数不补零，小数最多两位，旋转附加 °。进入编辑时使用完整精度，前后缀不参与数值解析。
- 链条开关控制等比缩放，保留手势开始时的 XYZ 比例；开关是视图偏好，不写作品历史。
- 标题菜单可重置全部变换、位置、旋转或缩放，复用既有 Transform Draft → Project Command。
- 通用 Inspector、UI Slot Inspector、Scene Transform 和显示设置采用 10px、1px 线宽折叠箭头。
  通用 Collapse 默认大小不变；小箭头保留常规命中区域。

## 验证

相关库测试已通过（eui、eui_components、scene_editor_frontend、ui_editor_frontend）；
之后增加可选小数位显示，InputNumber 的 13 项针对测试通过。
应用的 6 项 transform 回归及完整 TRS 回归通过，包含等比缩放单事务、重置、撤销、
保存关闭重开、九轴排列、菜单越过标题容器展开，以及原有只读/错误/无变化交互保护。

原生 macOS 窗口使用临时 `scene-viewport.cell`：选择实例，开启链条，键盘将 X 缩放
由 1 改为 2，确认三轴均为 2；打开标题菜单重置缩放，确认恢复 1；折叠/展开后位置
0/0.97/0、旋转 0/25/0 和缩放均保持。随后保存临时场景，未修改用户项目。
最终无补零格式另通过 Metal 画面复核，见上图。

```sh
cargo test --locked -p eui -p eui_components -p scene_editor_frontend -p ui_editor_frontend --lib
cargo test --locked -p cell_editor --lib transform
cargo test --locked -p cell_editor --lib full_trs_inspector
CELL_TRANSFORM_INSPECTOR_ONLY=1 cargo test --locked -p cell_editor --lib capture_scene_viewport_environment_gpu -- --ignored --nocapture
cargo build --locked -p cell_editor --bin cell_editor_desktop
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
```

Native 构建、wasm 编译、格式、文档及依赖检查通过。Web 本轮未做真实浏览器交互验收。
