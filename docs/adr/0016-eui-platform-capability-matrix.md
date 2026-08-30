# ADR-0016：EUI 平台能力矩阵与条件编译边界

- 状态：Accepted
- 日期：2026-08-30

## 背景

Cell 的 EUI 和 Workbench 共享 Widget、Theme、布局与命令契约，但窗口、标题栏、系统菜单和
辅助窗口属于平台能力。过去部分代码只区分 `wasm32` 与“非 Web”，容易把 macOS 已实现的
Overlay 标题栏或系统菜单能力错误地推广到 Windows；Web Floating Window 则要等到宿主创建
失败后才归还 View，应用无法在交互前表达能力差异。

首要支持顺序为 macOS 本地桌面、Web、Windows。平台支持必须描述当前真正实现的行为，不能把
操作系统理论上可实现的能力当成已经交付。

## 决策

1. `eui_winit::PlatformCapabilities` 是应用查询宿主能力的单一入口，使用 Rust 编译目标生成
   `PlatformKind`，并公开 Menu、Title Bar 和 Auxiliary Window 的实现状态。
2. 平台事实使用 `target_arch` / `target_os` 条件编译；可选产品能力以后使用 Cargo Feature。
   不使用分散的字符串平台判断或运行时猜测替代编译目标。
3. Workbench、ViewGrid、SideBarHost 等共享组件不依赖窗口系统，也不根据平台改变布局语义；
   应用组合根根据 `PlatformCapabilities` 选择宿主和入口。
4. 第一阶段能力矩阵如下：

   | 平台 | 命令入口 | 标题栏 | Floating Window |
   | --- | --- | --- | --- |
   | macOS | 原生全局系统菜单 + Quick Access | 原生按钮上的 EUI Overlay | 原生辅助窗口 |
   | Web | EUI Quick Access | 浏览器管理外层窗口 | 不可用，View 保留在原 Group |
   | Windows | EUI Quick Access | 系统标题栏 | 原生辅助窗口 |

5. `WindowSpec::Overlay` 必须经过宿主能力解析；不支持的平台回退为 `System`，并把实际解析结果
   传给窗口交互状态，不能只在窗口属性上回退。
6. Web 构建直接使用单窗口 `run_app`，不编译 Workbench Floating Window 应用和原生多窗口宿主
   组合；Web 中的 Float 请求在应用层被消费并提示不可用，View 不 detach。
7. macOS 的 78 px 交通灯 inset 由平台能力设置；Windows 与 Web 为 0，不能把 macOS 空白带入
   其它平台。
8. Windows 原生菜单栏、自绘无边框标题栏和 Web 浏览器弹出窗口不在本轮实现范围内；以后增加
   时先扩展能力枚举和验证矩阵，再改变应用呈现。

## 后果

- macOS 继续作为完整桌面交互基准，不丢失系统菜单、红黄绿按钮、双击最大化和多窗口。
- Web 不再携带 Workbench Floating Window 组合代码，也不会经历 detach/fail/restore 的瞬时状态。
- Windows 获得明确的可用路径：系统标题栏、Quick Access 命令入口和 winit 原生多窗口；未实现
  的原生菜单不会被文档或 API 误报为可用。
- 应用测试可以用 `PlatformCapabilities::for_platform` 验证三平台策略，不需要伪造编译目标。
- 新平台能力必须分别报告本地编译、Web/目标交叉编译和真实 GUI 行为，单个平台通过不能证明
  其它平台完成。

## 替代方案

- 在每个应用散布 `#[cfg]`：会重复平台判断并让相同能力出现不一致行为，因此拒绝。
- 把所有桌面平台视为 macOS：会造成标题栏和菜单状态与真实窗口不一致，因此拒绝。
- Web 继续模拟辅助窗口创建失败：虽然能归还 View，但交互反馈迟且仍保留无用代码，因此拒绝。

