# 图片浏览器与资源缩略图验收

日期：2026-09-12。基线：`88e6c18`，分支：`codex/image-resource-browser`。
范围与编码变体见[先行规划](image-resource-browser-plan.md)。本次只修改该 worktree。

## 已实现

- Asset View 的 Tiles / List 均显示图片内容；没有有效预览时保留类型图标。
- Material 使用自己的参数及贴图渲染材质球；Model 使用自身几何、变换、材质和 rest pose。
  仅在空闲时串行生成当前可见资源的离屏缩略图，CPU / GPU 缓存和资源读取都有预算。
- 图片单击进入临时中央页签；双击或 Enter 固定。支持适应、原始尺寸、指针缩放、
  平移、90° 旋转、棋盘格 / 深色 / 浅色背景及尺寸、通道和转换说明。
- PNG、JPEG、BMP、TGA、WebP、GIF、TIFF、HDR、OpenEXR，以及规划列明的二维
  DDS / KTX / KTX2 编码和 Cell Texture。动画与多页文件仅显示首帧 / 首幅图。
- 系统文件选择器导入复用 `ProjectCommand::ImportFiles`，支持单次多文件事务；
  预览、导航及派生缩略图不产生作者修改。

## 编译与自动回归

原始结果保存在[证据目录](evidence/image-resource-browser-2026-09-12/checks.json)。
以下计数是不同命令各自的结果，包含重叠用例，不相加作为“独立测试总数”。

| 检查 | 实际结果 |
| --- | --- |
| `cell_editor --lib --no-fail-fast` | 346 passed，6 ignored；集成全量回归，ignored 项不计为通过 |
| `eui_components --lib` | 最终滚动修复后 226 passed |
| 图片页签专项 | 新增撤销 / 恢复邻居加载、PNG 打开、临时 / 固定 / 分组生命周期、Scene 邻居关闭各 1 passed |
| 隐藏 Project 工具区 | 1 passed；覆盖区域、容器、折叠及不同停靠区域的图片 / 材质 / Model 兴趣集合 |
| 普通图片 decoder | 最终错误文案后 10 passed；DDS / KTX / block 的其他回归包含于 app 全量结果 |
| `cell_project --test image_imports` | 3 passed；格式分类、事务与只读拒绝 |
| `cell_3d` decode / model_projection / projection | 10 / 7 / 15 passed |
| `scene_editor` asset_resource_snapshot / resource_snapshot | 5 / 6 passed；包含精确版本、授权、预算、完整性、历史不变及只读重开 |
| Native 最终应用 | `--locked` 构建及独立 `.app` 打包成功 |
| WASM 最终代码 | `--locked` 检查 cell_editor、eui_components、scene_editor、render 成功 |

App 全量回归之后，实机发现的列表定位与删除页签问题分别通过组件包全量和相关页签专项复验。
没有在小修复后重新运行耗时的全套 Gizmo 搜索测试；没有将之前的全量运行冒称为最终代码的再次全量运行。

## 实际 Metal 像素回读

设备：Apple M4 / Metal。沙盒内明确返回没有可用适配器；随后使用同一批已编译测试在本机运行。

| 测试 | 结果与覆盖 |
| --- | --- |
| image_raster | 4 passed；超过旧 512 边限制的大图、24 张不同缩略图同帧、alpha、旋转裁剪、复用及容量拒绝后保留正常图片 |
| material_preview_gpu | 7 passed；金属度 / 粗糙度、各贴图独立 UV / transform、颜色空间、normal scale、五贴图并用及 palette 隔离 |
| static_scene_gpu | 13 passed；原场景资源、轮廓、网格、深度和编码顺序保持兼容 |
| AssetThumbnailHost | 显式启用的 GPU 测试 1 passed；红蓝材质球与不同模型轮廓，单一设备 / target 复用，不透明像素 |

两项材质像素回归初次失败来自测试夹具：负对照参数抵消、作者法线未归一化。
修正夹具后保留原像素容差和敏感性阈值，7 项全部通过。

## Computer Use 实机过程

使用本 worktree 构建的独立应用与 `/private/tmp/cell-image-browser-20260912.cell` 验收工程，
没有操作用户其他 Cell 窗口中的作品。截图与 AX 状态由 Computer Use 直接观察；没有用测试图片冒充应用截图。

1. 从系统项目选择器打开工程，实际看到图片自己的缩略图、默认文件夹图标，以及空闲生成的
   红色粗糙材质球、蓝色金属材质球、红色立方体和蓝色棱锥。
2. 单击 2048 × 1024 JPEG 在中央实际出图；HDR 显示色调映射说明；OpenEXR 透明区显示棋盘格；
   Cell Texture 从领域描述和像素块正确显示。原始尺寸、90° 旋转、平移、指针缩放以及三种背景均实际操作。
3. List 仍使用各自小缩略图；经系统选择器导入 JPEG、透明 PNG，以及一次多选的 BC1 DDS 与损坏 PNG。
   BC1 的实际四色块可见；损坏 PNG 保留默认图标，清除旧图并显示错误。最终文案为
   “文件数据损坏或不完整，请检查原文件后重新导入”。
4. 一次撤销同时移除该批 DDS / 损坏 PNG，先前导入保持；一次恢复带回两者。
   保存、关闭并在最终构建中重新打开，导入资源仍存在。
5. 实机发现滚动后单击可见行向下跳：既有 reducer 用内容坐标直接比较视口。
   修复后 List / Tiles 两条真实输入回归先红后绿；最终应用中段点击 KTX2 / DDS 保持列表位置。
6. 实机发现撤销活动图片后，Grid 选中邻居但 Controller 未激活，导致邻居长期 loading。
   修复通过完整批次清理后的正式 `open_document` 激活邻居。最终应用新导入一批样例，
   将固定 KTX2 移出 Browser 可视范围后撤销活动 DDS：KTX2 自动激活并实际出图；恢复后仍正常显示。
7. 以 `CELL_PROJECT_ACCESS=read-only` 运行最终二进制：Project 行显示只读标记，保存、
   导入及当前项目内创建 Blueprint / UI / Scene 的菜单项禁用，1536 × 768 PNG 仍实际出图。
   前后 41 个作者文件摘要完全相同。全局“创建项目 / 打开项目”仍可用。

查看操作前后核对 35 个原有作者文件，内容全部相同；导入源字节、撤销 / 恢复的文件存在性
及最终 6 个 GUI 导入文件的来源摘要见证据目录的 `cua-*.json`。作品历史 / Revision 不变还由 Controller 与资源快照回归验证，
不只依赖磁盘文件摘要。

## 范围与环境限制

- 不支持 DDS cubemap / array / volume、deep EXR、KTX BasisU / ETC1S / UASTC 转码及超压缩；
  会返回明确的不支持原因。完整编码范围以先行规划为准。
- 显示投影最长边 4096，超出时等比例降采样并明确标注；原始文件不被改写。
- WASM 已编译检查；本轮没有完成浏览器中的 WebGPU / IndexedDB GUI 验收。
- 全库环境检查仍报告历史截图等未实体化 LFS 文件。本次所需的 56 个字体、图标和 fixture
  已实体化，并逐一验证与 HEAD 内容相同；没有把这些资源的索引假修改提交。
- Computer Use 初次连接新应用出现超时，改用已登记 bundle identifier 后完成观察与操作；
  超时不作为功能验收通过的证据。

## 复现入口

```bash
cargo run --locked -p cell_editor --features image-browser-acceptance \
  --bin cell_image_browser_acceptance -- /tmp/new-images.cell /tmp/new-image-sources
CELL_PROJECT_PATH=/tmp/new-images.cell cargo run --locked -p cell_editor
```

生成器要求两个目标路径尚不存在。它通过正式生命周期、批量 ImportFiles、一次资源图发布与
检查点创建 29 张来源图片、一个 canonical Texture、两个 Material 和两个 Model，并验证保存重开。
生成器输出中的 GUI / GPU `pending` 是生成阶段状态；本次独立实际验收结果以上文和证据日志为准。
