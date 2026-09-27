# 蓝图断线光标与融合亮边验收画面

基线：`main@83d02410`，同一真实 `CellEditor` 蓝图夹具，Metal 1600×1000。
执行 `cargo test --locked -p cell_editor --lib capture_blueprint_fusion_drag_gpu -- --ignored --nocapture`。
画面由正式 ProjectSession、输入帧和 UI/GPU 提交路径产生，不是手绘示意。

- [断线光标](disconnect-cursor.png)：断线 SVG 在深色徽底上清晰覆盖节点文字；
  [放大细节](disconnect-detail.png)。
- [拖线融合](sdf-fusion.png)：Pin 类型色填充，边缘亮线与短距离彩色光晕；
  [放大细节](fusion-detail.png)。

与修复前相同夹具 RGBA 对照：断线光标仅在 `(916,364)–(947,395)` 区域
出现变化，共 799 像素；12px 融合仅在 `(1059,183)–(1086,203)` 区域
出现变化，共 345 像素；22px 融合仅在 `(1049,183)–(1086,203)` 区域
出现变化，共 575 像素。其它蓝图画面未变。

实际 GPU validation 通过；Web wasm 编译通过。原生窗口中的实体鼠标指针、
触控板和真实浏览器交互仍需手工确认，离屏图不替代这些交互检查。
