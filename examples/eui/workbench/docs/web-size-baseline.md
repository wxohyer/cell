# Workbench Web 体积基线与后续优化

## 当前阶段决策

Workbench 当前阶段以功能完整性、交互正确性和 Desktop/Web 行为一致为第一优先级。
Web 体积优化暂不阻塞 View、Panel、布局、拖放、多窗口和渲染能力的实现；在工作台主要能力
稳定后，再以独立里程碑进行体积、启动时间和资源交付优化。

这份记录是后续优化的测量基线和问题清单，不表示下列优化已经实现，也不改变
[EUI 统一字体资源系统](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0013-eui-font-resource-system.md)的现有决策。

## 2026-08-30 基线

测量对象为：

```bash
cd examples/eui/workbench
NO_COLOR=false trunk build --release
```

当前产物大小：

| 产物 | 大小 |
| --- | ---: |
| 原始 WASM | 18,639,840 bytes |
| WASM Gzip `-9` | 8,616,067 bytes |
| WASM Brotli `-q 11` | 7,080,317 bytes |
| JavaScript 引导文件 | 138,217 bytes |

当前内嵌字体总计 11,874,216 bytes，其中：

| 字体 | 大小 |
| --- | ---: |
| SimSun CJK fallback | 10,499,104 bytes |
| Inter Regular + Semibold | 831,384 bytes |
| JetBrains Mono Regular + Semibold | 543,728 bytes |

因此，当前约 7–8 MB 的首包主要由完整中文 fallback 字体形成，不能直接解释为
Workbench UI 代码已经达到同等体积。`FontManager::new()` 会注册全部内置字体，Web 构建又
无法扫描系统字体，所以这些字节当前进入同一个 WASM。传输压缩后的大小也不等于运行时内存；
浏览器仍需实例化原始 WASM、解析字体并分配 glyph atlas 和 GPU 资源。

当前 `index.html` 使用 `data-wasm-opt="0"`，发布链路尚未执行 `wasm-opt` 后处理。
Workbench 同时创建完整 EUI 内置 Widget 注册表，并调用
`register_declarative_factories` 注册全部组合组件；同一 Web 包还同时保留 WebGPU 与 WebGL2
后备路径。这些属于字体之后的次级优化候选。

同日完成首轮平台能力拆分后，Web 不再编译 Workbench 的 Floating Window 应用组合，产物变为：

| 产物 | 平台拆分后 | 相对上述基线 |
| --- | ---: | ---: |
| 原始 WASM | 18,632,455 bytes | -7,385 bytes |
| WASM Gzip `-9` | 8,614,269 bytes | -1,798 bytes |
| WASM Brotli `-q 11` | 7,076,965 bytes | -3,352 bytes |

这次变化的目标是消除 Web 原生窗口代码和错误能力路径，不以体积收益作为验收标准。数据也再次
说明完整中文字体仍是首包主因，后续体积优化顺序保持不变。

## 功能优先期间的约束

在进入专门优化里程碑之前：

- 新功能仍需保持 `wasm32-unknown-unknown` 编译通过；
- 不为了减少体积破坏 Desktop/Web 的公共 Widget、Theme 和布局契约；
- 不删除 WebGL2 后备、中文 fallback 或声明式组件，只为了让一次构建数字变小；
- 新增大型字体、图片、模型或其它二进制资源时，必须记录来源和大小，避免无意继续内嵌；
- 每次正式 Web 发布保留原始、Gzip、Brotli 三种大小，使用相同命令和构建环境比较；
- 体积增长若来自功能实现，应先记录原因，不在当前功能任务中顺带做跨模块重构。

## 后续优化顺序

### 第一阶段：字体交付

优先将字体内容与 WASM 代码解耦：

1. Desktop 继续允许内置完整字体，Web 使用独立的字体资源提供器；
2. Web 首屏只加载必要的 UI/代码字体和小型中文子集；
3. 完整 CJK 字体按需下载并通过 `FontManager` 注册；
4. 使用内容哈希和长期缓存，离线模式在首次下载后复用；
5. 保持布局和绘制使用相同字体字节，不能用浏览器 CSS 字体冒充 EUI 字体。

这一阶段预计收益最大。是否采用 WOFF2、TTF 子集或分段 Unicode 字体，应以 `fontdue` 的实际
输入能力、中文覆盖范围和首帧时间验证后决定。

### 第二阶段：发布构建优化

- 增加专用 WASM release profile，评估 `opt-level = "z"`、LTO、单 codegen unit、
  `panic = "abort"` 和符号裁剪；
- 恢复并评估 `wasm-opt -Oz`，记录优化前后的体积、构建时间和运行回归；
- 生产构建关闭不需要的日志和诊断路径，错误页面仍保留可定位信息；
- 服务器必须以 `application/wasm` 提供文件，并启用 Brotli/Gzip 和哈希资源长期缓存。

### 第三阶段：组件与后端裁剪

- 将完整声明式注册拆成按应用组合的注册集合，避免 Workbench 引用未使用的组件工厂；
- 为较大的可选组件建立 feature 边界，保持公共契约稳定；
- 测量 WebGPU 与 WebGL2 同包的真实成本，再决定是否生成现代/后备两个构建；
- 使用体积分析工具确认函数和数据段来源，不依据依赖名称猜测收益。

## 启动优化的条件

满足任一条件时，应建立独立优化任务，而不是继续延后：

- Workbench 主要布局、拖放和 View Container 能力进入稳定状态；
- Brotli 首包超过 10 MB，或一次功能变更使其增长超过 15%；
- 目标网络环境的首次可交互时间持续超过产品预算；
- 字体解析、WASM 实例化或 GPU 初始化成为可复现的启动瓶颈；
- Web 应用需要离线、移动网络或大量第三方插件场景。

优化任务应分别报告下载体积、解压后体积、字体与 atlas 内存、WASM 实例化、GPU 初始化、
第一帧和首次可交互时间。不能只用一个压缩文件大小判断完成度。
