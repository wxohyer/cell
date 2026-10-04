# 贝塞尔预设库 JSON

`load_bezier_presets` / `save_bezier_presets` 保留 Preset 列表 API，独立文件使用唯一当前信封：
`format_generation=cell-baseline-1`、`schema_id=cell.bezier_preset_library`、`schema_version=1`。
三个字段必须显式存在；旧裸数组、其他格式身份、未知版本和未知字段明确拒绝。

正文 `presets` 保存名称及 x1/y1/x2/y2；保持 CSS 贝塞尔参数语义，包括有限的 y 轴 overshoot。
写入拒绝非有限数值，不输出无法重开的 null 坐标。加载只读，不转换或改写来源。

验证：`cargo test --locked -p animation`。
