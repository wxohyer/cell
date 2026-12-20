# Cell 外部内容资源与字体管理系统设计方案

- **状态**：设计提案（待分期实施）
- **日期**：2026-12-20
- **适用范围**：`eui_font`、`cell_content`（拟新增）、`cell_project`、`app/cell_editor`、`app/cell`、`scripts/package_macos_app.py` 及 Web/WASM 静态发布

## 1. 背景与现状问题

当前 Cell 桌面端与 Web 端存在两类资源耦合问题，随着编辑器内置素材、项目模板与示例工程的引入，继续沿用现有方式会直接拖累二进制体积、冷启动性能与维护成本：

1. **大体积字体与环境贴图被编译期硬编码进二进制**
   - `eui_font/build.rs` 通过 `include_bytes!` 将 `eui/assets/fonts/` 下 7 个字体文件（合计约 **12.4 MB**，其中 `simsun.ttf` 占 **11 MB**）全部编入 `.rodata`，所有桌面端、CLI、测试与 WASM 产物均被迫携带。
   - `app/cell_editor/src/ui/model_controls/hdr/` 下的 3 张 `.hdr` 环境贴图及预览图同样通过 `include_bytes!` 内嵌。
2. **字体解析优先级倒置**
   - `FontSourceKind` 排序为 `Application < System < BuiltIn`，但 `FontManager::register_bundled_defaults()` 将打包的 `Inter` 与 `JetBrains Mono` 注册为 `FontSourceKind::Application`，导致桌面端内置字体反过来压过操作系统原生字体（如 macOS 的 `SF Pro Text` / `SF Mono`、Windows 的 `Segoe UI` / `Cascadia Mono`）。
3. **缺少统一的外部内容体系**
   - 编辑器后续需要内置标准模型、材质球、通用贴图、特效预设、项目模板以及演示 Demo。若各子系统各自约定目录与加载方式，将导致打包、签名校验、缓存与跨平台定位碎片化。

## 2. 设计目标与核心原则

1. **清晰划分二进制与外部内容边界**
   - **保留在二进制内（极小、强耦合）**：核心 UI SVG 图标（`cell_icons`）、WGSL 着色器源码、纯代码生成的基础占位几何体。
   - **全部移至外部内容层**：后备字体包、HDRI 环境贴图与棚拍预览图、引擎内置基础资产（Engine Content）、官方素材包（Starter Packs）、项目模板（Templates）、演示工程（Samples）。
2. **系统字体优先、外部字体兜底、零常驻开销**
   - 桌面端默认命中操作系统原生字体（UI、等宽、CJK）；外部字体仅在系统缺失、缺字或无系统字体（如 Web/WASM、精简 Linux 容器）时按需触发。
   - 所有外部资源严格遵守“**启动只读轻量清单，载荷按需懒加载**”，常规桌面启动不读取 `simsun.ttf` 与内置大资产。
3. **统一外部内容底座（`cell_content`）**
   - 字体、HDRI、内置资产、模板与 Demo 共享同一套目录规范、三级叠加挂载、安全路径校验、SHA-256 指纹与跨平台定位器。
4. **保持 `.cell` 与 `.cellapp` 单文件自包含**
   - 借鉴 UE5 的只读内容库浏览体验，但一旦内置资产被拖入当前项目，自动将其依赖闭包物化（导入并去重）到 `.cell` 项目中，确保项目离线拷贝与发布 `.cellapp` 永不丢失资源。

## 3. 总体架构与 Crate 职责边界

新增零 GUI、零渲染依赖的基础 crate **`content/`（`cell_content`）**，各模块职责与依赖方向如下：

| 模块 | 职责边界 |
| :--- | :--- |
| `cell_content`（新增） | 跨平台资源根定位（Bundled / User）、三级叠加挂载、防路径穿越与符号链接逃逸校验、各类 `manifest.json` Schema 解析、按需下载缓存状态管理 |
| `eui_font`（重构） | 重构 `FontSourceKind` 优先级、新增 `FaceBytes::ExternalFile` 惰性加载、基于 SHA-256 的 hint 兼容豁免、对接 `cell_content` 字体清单 |
| `cell_project`（复用扩展） | 复用 `CELLPKB1` 资源包（`resource_package.rs`）校验与导入能力，补充单资产依赖闭包提取、来源去重导入与模板无损克隆接口 |
| `app/cell_editor`（接入） | 启动页（Welcome Hub）、内容浏览器只读库视图（`/Engine`、`/Library`）、拖入自动物化、外部 HDRI 异步加载 |
| `scripts/package_macos_app.py`（接入） | 将核心 `cell_content/` 作为受管资源打入 `.app/Contents/Resources/cell_content/`，并纳入 `cell-dev-build.json` 校验回执 |

## 4. 统一目录布局与三级叠加挂载

### 4.1 外部内容目录规范

源码仓根目录维护 `content/`（发布时打包为 `cell_content/`）：

```text
cell_content/
├── manifest.json                         # 根清单（schema、引擎兼容范围、子模块索引）
├── runtime/
│   ├── fonts/
│   │   ├── manifest.json                 # 兜底字体与数学字体清单
│   │   ├── inter/
│   │   ├── jetbrains-mono/
│   │   ├── katex/
│   │   └── simsun.ttf
│   └── environments/
│       ├── manifest.json                 # HDRI 环境贴图与棚拍预览图清单
│       ├── hdr/
│       └── previews/
├── engine_content/
│   ├── pack.json                         # 只读索引（资产目录、分类、标签、缩略图映射）
│   ├── thumbnails/                       # 轻量缩略图（供内容浏览器秒开）
│   └── engine_content.cellpack           # CELLPKB1：基础模型、母版材质、通用贴图
├── starter_packs/
│   └── <pack_id>/                        # 例如 starter_materials / starter_vfx
│       ├── pack.json
│       ├── thumbnails/
│       └── <pack_id>.cellpack
├── templates/
│   ├── index.json                        # 模板分类顺序与元数据入口
│   └── <category>/<template_id>/         # blank / 3d / effects / ui_blueprint
│       ├── template.json
│       ├── cover.png
│       └── template.cell
└── samples/
    ├── index.json                        # 示例工程索引（含本地与远程按需下载项）
    └── <sample_id>/
        ├── sample.json
        ├── cover.png
        └── project.cell                  # 本地存在时直开；远程项下载至 User 层
```

### 4.2 三级叠加挂载（Layered Mount）

运行时采用与 UE5 类似的分层挂载，按如下顺序解析资源根目录：

1. **安装包只读层（Bundled，必带轻量核心）**
   - 环境变量覆盖：`CELL_CONTENT_DIR`（最高优先级，便于开发、CI 与 CLI 调试）。
   - macOS `.app`：`<exe>/../Resources/cell_content/`
   - Windows / Linux：`<exe_dir>/resources/cell_content/`（Linux 兜底 `/usr/share/cell/cell_content/`）
   - 开发期源码运行（仅 `cfg(debug_assertions)` 或存在工作区标记时）：`<workspace>/content/`
2. **用户共享库层（User Content，可写）**
   - macOS：`~/Library/Application Support/Cell/Content/`
   - Windows：`%LOCALAPPDATA%/Cell/Content/`
   - Linux：`$XDG_DATA_HOME/cell/content/`（默认 `~/.local/share/cell/content/`）
   - 用途：存放按需下载的大体积 Demo、官方扩展素材包、用户自定义模板与个人跨项目素材库，**绝不写入 `.app` 内部，不破坏代码签名**。
3. **当前项目层（Project Content）**
   - 当前打开的 `.cell` 项目自身资产。

### 4.3 路径与文件安全边界

`cell_content` 所有文件访问统一经过安全守卫：
- 清单内路径必须为规范相对路径，拒绝绝对路径、盘符、`..` 穿越、空字节与控制字符。
- 打开文件前校验真实路径位于挂载根内且无符号链接逃逸。
- 强制文件大小上限：清单 ≤ 4 MiB，单字体文件 ≤ 64 MiB，HDRI ≤ 64 MiB，`.cellpack` 遵循 `RESOURCE_PACKAGE_MAX_BYTES`（512 MiB）。

## 5. 清单协议设计（Manifest Schema v1）

所有清单结构体启用 `#[serde(deny_unknown_fields)]`，并在构建与 CI 阶段校验完整性。

### 5.1 字体清单（`runtime/fonts/manifest.json`）

```json
{
  "schema": 1,
  "fonts": [
    {
      "id": "cell-inter-regular",
      "role": "ui",
      "family": "Cell Inter",
      "weight": 400,
      "style": "normal",
      "path": "inter/Inter-Regular.ttf",
      "collection_index": 0,
      "bytes": 411648,
      "sha256": "<hex>"
    },
    {
      "id": "cell-jetbrains-mono-regular",
      "role": "monospace",
      "family": "Cell JetBrains Mono",
      "weight": 400,
      "style": "normal",
      "path": "jetbrains-mono/JetBrainsMono-Regular.ttf",
      "collection_index": 0,
      "bytes": 270336,
      "sha256": "<hex>",
      "hint_compat_profile": "jetbrains_mono_loopcall"
    },
    {
      "id": "cell-cjk-fallback",
      "role": "cjk_fallback",
      "family": "Cell SimSun Fallback",
      "weight": 400,
      "style": "normal",
      "path": "simsun.ttf",
      "collection_index": 0,
      "bytes": 11534336,
      "sha256": "<hex>"
    },
    {
      "id": "cell-math-regular",
      "role": "math",
      "family": "Cell Math",
      "weight": 400,
      "style": "normal",
      "path": "katex/KaTeX_Main-Regular.ttf",
      "collection_index": 0,
      "bytes": 54272,
      "sha256": "<hex>"
    }
  ]
}
```

### 5.2 内置资产包索引（`pack.json`）

通过独立 `pack.json` + `thumbnails/` 实现**不解压整包即可在内容浏览器秒开目录、搜索与展示缩略图**：

```json
{
  "schema": 1,
  "pack_id": "engine_content",
  "mount": "engine",
  "display_name": "引擎内置内容",
  "version": "1.0.0",
  "package_file": "engine_content.cellpack",
  "package_sha256": "<hex>",
  "package_bytes": 4821000,
  "entries": [
    {
      "asset_id": "00000000-0000-4000-8000-000000000101",
      "virtual_path": "/Engine/Meshes/MaterialSphere.cellmodel",
      "kind": "Model",
      "display_name": "材质预览球",
      "category": "Models/Primitives",
      "tags": ["sphere", "preview", "standard"],
      "thumbnail": "thumbnails/material_sphere.png",
      "dependency_count": 1
    }
  ]
}
```

### 5.3 模板与示例清单（`template.json` / `sample.json`）

```json
{
  "schema": 1,
  "id": "vfx-four-stroke-engine",
  "kind": "sample",
  "category": "effects",
  "title": "四冲程汽油机火焰与音效联动",
  "summary": "展示 3D 模型、火焰体积特效、蓝图状态机与 48kHz 音频同步。",
  "tags": ["3D", "火焰特效", "蓝图", "音频"],
  "cover": "cover.png",
  "min_engine_version": "0.1.0",
  "availability": {
    "mode": "bundled",
    "project_file": "project.cell",
    "sha256": "<hex>",
    "bytes": 18402011
  }
}
```

当 `availability.mode` 为 `"remote"` 时，携带 `download_url`、`sha256`、`bytes`，客户端展示卡片与大小，用户点击后下载至 User Content 层并校验落盘。

## 6. 子系统 A：字体管理系统重构（`eui_font`）

### 6.1 四级解析优先级

将 `FontSourceKind` 调整为清晰的三层来源 + 未解析诊断：

```rust
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FontSourceKind {
    Application,      // 1. 项目/主题显式注册字体（以及显式请求的 Cell Math）
    System,           // 2. 操作系统原生字体（桌面端默认优先命中）
    BundledFallback,  // 3. 外部后备字体资源包（系统缺失/缺字/Web 兜底）
}
```

- 移除 `register_bundled_defaults()` 将 `Inter` / `JetBrains Mono` 注册为 `Application` 的逻辑，改为统一作为 `BundledFallback` 登记。
- `Cell Math` 仍保持显式字族（`MATH_FAMILY`），不加入普通 UI / CJK 回退链，仅在公式排版请求时按需加载外部 KaTeX TTF。

### 6.2 补强平台系统字体发现（`eui_font/src/system.rs`）

在保留 `fontdb` 懒映射机制的前提下，补齐各平台等宽字体候选：

- **macOS**：UI `["SF Pro Text", "Helvetica Neue"]`；等宽 `["SF Mono", "Menlo", "Monaco"]` + `Family::Monospace`；CJK `["PingFang SC", "Hiragino Sans GB", "Arial Unicode MS"]`。
- **Windows**：UI `["Segoe UI"]`；等宽 `["Cascadia Mono", "Consolas"]` + `Family::Monospace`；CJK `["Microsoft YaHei UI", "Microsoft YaHei", "SimSun"]`。
- **Linux**：UI `["Noto Sans", "DejaVu Sans", "Liberation Sans"]`；等宽 `["JetBrains Mono", "DejaVu Sans Mono", "Liberation Mono"]` + `Family::Monospace`；CJK `["Noto Sans CJK SC", "WenQuanYi Micro Hei", "Droid Sans Fallback"]`。

### 6.3 外部字体惰性加载与 SHA-256 指纹豁免

在 `eui_font/src/data.rs` 的 `FaceBytes` 中新增 `ExternalFile`：

```rust
#[cfg(not(target_arch = "wasm32"))]
ExternalFile {
    path: std::path::PathBuf,
    expected_sha256: Option<[u8; 32]>,
    loaded: std::sync::OnceLock<Result<(Arc<[u8]>, FileStamp), FontLoadError>>,
}
```

运行流程：
1. **登记阶段（零磁盘 I/O）**：`FontManager::register_external_fallback_manifest()` 仅登记元数据，不打开 `.ttf`。
2. **首次命中阶段（按需加载）**：仅当系统字体链未覆盖目标字形、实际回退到 `BundledFallback` 时，`with_bytes()` 才触发 `OnceLock` 读取文件并依次校验：文件大小上限 -> SHA-256 指纹 -> `validate_metadata()`，同时保存 `FileStamp` 防止运行期文件被外部篡改。
3. **Hint 兼容豁免解耦**：原先 `manager.rs` 通过比对编译期静态字节切片为 JetBrains Mono 启用 `LOOPCALL` 无指令重画豁免；外置后改为核对已通过校验的 `expected_sha256`（仅匹配清单中声明的官方 JetBrains Mono 指纹），彻底移除 `include_bytes!` 依赖。
4. **优雅降级**：若外部 `fonts/` 目录缺失，桌面端依赖系统字体仍可完整启动与排版，仅在 `FontRegistrationReport.warnings` 记录告警。

### 6.4 Web / WASM 异步加载策略

浏览器无法获取系统字体字节，WASM 端采用分级异步拉取：
- 首屏拉取 `runtime/fonts/manifest.json` + 轻量 `Inter-Regular` / `JetBrainsMono-Regular`（约 660 KB），不阻塞首屏。
- 遇到未覆盖的 CJK 字符或公式组件时，再异步 `fetch` `simsun.ttf` 或 `KaTeX` 字体，完成后注册到 `FontManager` 并触发图集失效重排。

## 7. 子系统 B：Engine Content 与 Starter Packs

### 7.1 首批内置内容规划

- **`engine_content`（随主程序必带，控制在 5～8 MB）**：
  - **基础模型**：材质预览球（含完整 UV 与切线）、标准立方体、倒角圆柱、地面展台、平面。
  - **基础 PBR 母版材质**：哑光塑料、拉丝金属、清漆、玻璃、自发光、棋盘格调试材质。
  - **通用基础贴图**：UV 棋盘格、平直法线图、Perlin / Worley 噪声图、软圆/烟雾/火焰基础粒子贴图（512px）。
- **`starter_packs`（首期精选轻量包，后续按需扩展下载）**：
  - `starter_materials`：12～20 个开箱即用的常见材质球（金属/木纹/石材/织物/玻璃）。
  - `starter_vfx`：5～8 个即拖即用的火焰、烟雾、火花 `.fx` 预设。

### 7.2 虚拟命名空间与“拖入自动物化”

1. **内容浏览器双视图**：左侧树形栏提供可折叠的只读区域（类比 UE5 `Show Engine Content`）：
   - `/Project/...`（当前项目，可读写）
   - `/Engine/...`（`engine_content`，只读）
   - `/Library/<pack_id>/...`（`starter_packs` 与用户共享库，只读）
2. **零拷贝预览**：双击只读库中的模型、材质或特效，直接从只读 `.cellpack` 读取对应资产进入预览视口，不污染当前项目。
3. **拖入项目自动物化与去重**：
   - 将只读库资产拖入场景或属性槽位时，从 `.cellpack`（`CELLPKB1`）中抽取目标资产及其完整依赖闭包，通过 `cell_project::import_resource_package` 导入当前项目的 `/Imported/Library/<pack_id>/...`。
   - 记录来源标识 `(pack_id, source_asset_id, content_hash)`，多次拖入同一资产自动复用已有 `AssetId`（幂等去重），且完整纳入编辑器 Undo/Redo 栈。

## 8. 子系统 C：项目模板、演示 Demo 与 Welcome Hub

### 8.1 项目模板分类与无损创建

首批规划 4 类模板：

| 分类 | 模板名 | 预置内容 |
| :--- | :--- | :--- |
| `blank` | 空白项目 | 标准空项目结构与默认目录 |
| `3d` | 3D 材质与模型展台 | 展台场景、HDRI 环境光、标准预览球与基础相机控制器 |
| `effects` | 粒子与火焰特效实验室 | 预设火焰/火花 `.fx` 资产、预览地面与特效调试视角 |
| `ui_blueprint` | 交互 UI 与蓝图起点 | 带控件的 UI 场景与已绑定事件的示例蓝图 |

**无损创建约束**：从 `template.cell` 创建新项目时执行字节级/快照级无损拷贝，仅重写项目头元数据（新 `ProjectId`、项目名、创建时间），**严格保留所有资产的 `AssetKind`、`saved_revision` 与 raw/paged 存储模式**。

### 8.2 演示工程（Samples）打开策略

首批整理 2～3 个代表性 Demo（如四冲程汽油机 + 火焰特效 + 音效联动、PBR 材质展台、蓝图交互示例），支持两种模式防止破坏原版：
- **只读试玩模式**：复制到临时工作区打开，标题栏标识 `[示例预览]`，关闭后自动清理临时副本。
- **克隆编辑模式**：用户在试玩中触发保存，或直接选择“以此创建我的项目”时，弹窗选择保存路径转为正式可写 `.cell` 项目。

### 8.3 启动页（Welcome Hub）

无命令行指定项目启动编辑器时展示三栏式 Project Hub：
- **最近项目**：展示历史 `.cell` 路径、缩略图、修改时间及“打开本地项目”入口。
- **新建项目（Templates）**：按分类筛选模板卡片，填写名称与路径后一键创建。
- **示例工程（Samples）**：展示封面、能力标签（3D / 特效 / 蓝图 / 音频）与体积；本地已安装项一键试玩，远程项点击后展示进度条下载校验至 User Content 层。

## 9. 打包、构建校验与测试体系

1. **移除 `include_bytes!` 并统一资源门禁**
   - 删除 `eui_font/build.rs` 的代码生成逻辑，不再生成 `OUT_DIR/bundled_fonts.rs`。
   - 将 `eui/build_support/font_validation.rs` 升级为统一资源校验脚本（如 `scripts/validate_content.py`），在 CI 与打包前检查 `content/` 下全部 `manifest.json` 的 Schema、文件存在性、非 Git LFS 指针、SFNT/HDR/`CELLPKB1` 魔数及 SHA-256。
2. **macOS `.app` 打包集成（`scripts/package_macos_app.py`）**
   - 新增受管资源目录 `CONTENT_ROOT = Path('Contents/Resources/cell_content')`。
   - 打包前校验核心内容清单，将其复制到 staging 目录，并将内容清单根哈希写入 `Contents/Resources/cell-dev-build.json`，沿用现有的原子交换（`RENAME_SWAP`）与 `--update` 防篡改校验。
3. **核心回归测试矩阵**
   - `eui_font` / `eui` 单元测试通过 `test-support` 从工作区 `content/runtime/fonts/` 加载夹具。
   - 新增 4 组关键回归测试：
     1. 桌面端 `platform_default()` 拉丁与中文均优先命中 `FontSourceKind::System`，且 `simsun.ttf` 零读取；
     2. 模拟外部 `fonts/` 缺失时，桌面端仍正常初始化排版并记录 `FontRegistrationReport` 告警；
     3. 从 `template.cell` 创建新项目后，全部资产 `(kind, saved_revision, is_raw)` 1:1 一致；
     4. 从只读 `.cellpack` 多次拖入同一材质，项目内去重为单份资产，离线打开与导出 `.cellapp` 无外部依赖。

## 10. 分期实施里程碑

| 阶段 | 核心交付 | 验收指标 |
| :--- | :--- | :--- |
| **Phase 1：底座与运行时资源外置** | 新增 `cell_content`；重构 `eui_font`（系统优先 + `ExternalFile` 懒加载）；外置 3 张 HDRI；接入 `package_macos_app.py` | 桌面二进制体积减少 ≥ 12 MB；常规启动 `simsun.ttf` 读取次数为 0；`eui_font` 与打包测试全绿 |
| **Phase 2：模板、Demo 与 Welcome Hub** | 落盘 `templates/` 与 `samples/` 清单；整理首批模板与 Demo；上线启动页与试玩/克隆流程 | 首次打开即可体验 Demo 或按模板新建项目；新建项目资产无损校验 100% 通过 |
| **Phase 3：Engine Content & Starter Packs** | 基于 `CELLPKB1` 实现 `/Engine` 与 `/Library` 只读挂载；内容浏览器双视图与“拖入自动物化去重” | 拖入内置模型/材质后离线打开 `.cell` 与 `.cellapp` 零缺失；重复拖入零冗余 |
| **Phase 4：User Content 与按需下载** | 打通用户共享库可写层；支持远程大体积 Demo/素材包按需下载与 SHA-256 校验 | 主安装包保持轻量；扩展包下载不破坏 macOS `.app` 签名 |
