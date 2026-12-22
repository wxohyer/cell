# Plot Studio · EUI + 蓝图 MathExpression 函数绘图工作室

结合 `eui` 声明式界面、`eui_components::Plot` 与蓝图 `blueprint_definition::MathExpression` 内核的交互式数学函数绘图示例。

## 演示能力

- **蓝图 `MathExpression` 实时驱动**：所有曲线均通过 `blueprint_definition::MathExpression::parse` 与 `eval_with_values` 直接解析求值，零硬编码数学公式；自由变量自动推导并映射到右侧参数滑杆，实时展示蓝图动态输入/输出引脚签名。
- **教科书级公式渲染**：直接将 `MathExpression::equation_latex()` 接入 `eui::MathFormula`。
- **丝滑的 `Plot` 交互与视觉**：
  - 左右各 50% 屏宽过采样（Overscan）+ 2048 单帧预算，拖动平移零裁剪、零“更新中”闪烁；
  - 滚轮缩放、右上角竖排 `+ / − / ⌂`、画布双击复位均走对数空间临界阻尼弹簧；
  - 切换预设、修改公式或滑动参数时，曲线自动进行平滑形变过渡动画；
  - 支持多曲线同屏（`f` / `g` / `h`）、共线 Hover 探针、渐近线与定义域安全断段；
  - 画布内支持 `@drag:probe` 可拖动采样点，实时联动显示 `(x₀, f(x₀))` 与切线斜率 `f'(x₀)`；
  - 顶部一键切换深/浅主题、沿轴/边框刻度与 `1:1` 等比例坐标。

## 运行与验证

```bash
# 运行独立桌面窗口
cargo run --locked -p plot_studio

# 运行无窗口回归测试
cargo test --locked -p plot_studio
```
