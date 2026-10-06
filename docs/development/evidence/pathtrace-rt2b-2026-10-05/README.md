# RT2b 源相机、EXR 与最小化作业

基线 `692a9f05`，Apple M4／Metal。所有来源只读，图像和作业为派生预览。

## 来源与解码

[环境 manifest](environment-manifest.json) 记录同源 1K HDR/EXR 的官方 URL、大小、SHA-256、
API MD5 与取得时间。素材为 [Studio Small 09](https://polyhaven.com/a/studio_small_09)，
[官方许可](https://polyhaven.com/license) 为 CC0；原文件只留在本机 ignored Host cache。
可用 [下载脚本](../../../../arena/raytrace/scripts/fetch-environments.py) 重建缓存；脚本和菜单均
核对摘要，不覆盖已有不匹配文件。

EXR 先校验单层 RGB(A)、half/float 全分辨率通道、重合 data/display window、线性
Rec.709/D65、单 mip、字节／像素／尺寸／tile／块数量预算。当前只接受 compression 0–7，
明确拒绝 DWA/HTJ2K、deep、multipart、异色域及隐式 crop。限制覆盖锁定 EXR 库在实际读取
之前按声明块长分配缓冲的路径，不以总像素预算代替块预算。

## CPU、编译与 GPU

- Arena lib：20 项通过，包括 7 项源相机、2 项 EXR、冻结候选恢复、取消／样例／快速场景
  切换与正交交互；最终新增状态断言另复跑 3 项通过。
- Render 相机数学 2 项通过；实际 Metal Job 5 项、生产 shader 1 项通过。
- Arena all-targets check、两个 Native 二进制 build、render pathtrace 与 Arena lib wasm check 通过（Arena 样例有 11 个既有 unused 函数 warning）。
- 根与 Arena fmt、diff、环境 LFS 检查通过；文档检查通过 429 个文件。

[GPU 运行记录](gpu-runs.json) 保存固定 Cornell、材质球、Rover 和实际 EXR 材质球的命令、
输出、内容摘要与统计。各成功结果 256²／16 SPP，线性数值有限，invalid samples=0。
这是功能 smoke 与固定对照，没有重复性能测量或正式画质验收。

[相机 fixture](camera-fixture.json) 包含两个无默认场景、透视与正交相机。由同一 GLB 导入
草稿的选中节点／源身份／canonical TRS 提取；菜单相机 key 带冻结内容身份。非均匀祖先造成
的剪切、反射、退化基底与不可表示投影明确不可激活。
[源相机 CLI 记录](source-camera-gpu-runs.json) 的两组最终结果均为 256×171／16 SPP；最长边
256 按源 aspect 1.5 取整。记录中的早期 PNG encoder 尺寸断言失败已保留；修正为使用实际
image/job 尺寸后，两组 PNG 与 NPY 均成功，覆盖率和浮点值有效。

### 数值对照的实际边界

[基线差值](baseline-deltas.json) 完整记录 RT0 到当前版的线性差值。Cornell 的 PNG／三份
NPY 全部逐字节一致；材质球 PNG 与 albedo 一致，其 beauty／normal 浮点存在差异；Rover
存在 PNG／线性／guide 差异。三组 coverage 均逐像素相同。材质球 beauty 四通道 RMSE 约
`2.27e-7`；Rover 约 `1.996e-3`，最大单分量差值 `0.3618`。当前 camera shader 扩展后的
数值不再证明所有场景逐位等价；RT3 的多 seed、能量与细节验收仍需独立完成。

## Native

独立 QA 使用小型 fixture（菜单名为 Models · Perseverance，并非 NASA 实物），不改变
用户的 RT1／RT2 窗口。无默认场景的导入明确提示选择；选择 Front scene 成功，源正交
相机激活后显示高度 4、FOV 灰态，实际目标 768×512。随后选择缓存 EXR，日志确认
`aristea_qa_studio.exr`、1024×512 浮点环境，渲染完成。

![源正交相机](native-source-orthographic.png)

![EXR 实际出图](native-exr.png)

对应 AX 状态：[源相机](native-source-orthographic-state.txt)、[EXR](native-exr-state.txt)。
候选身份、快速交叉输入和取消的最终修正由 CPU 回归补证；不是每个竞态都经过人工操作。

### 真正最小化期间完成新作业

最终 QA 将目标设 64 SPP，重置后点击当前 AX 树的系统最小化按钮；直到完成才读取窗口。
[最小化日志](native-minimized-job.log) 中，`Occluded(true)` 后同一 epoch=291 依次完成
1–64 个全图 sweep，期间没有 present；恢复前已完成 64 SPP。至少 64 个全图 sweep 需要
连续新编码／提交，不可能只靠退休最小化前的一份回执。恢复后 AX 显示 64/64，实际完整图：

![恢复后的完整作业](native-background-complete.png)

[恢复后的 AX 状态](native-background-complete-state.txt)。界面 4.2 秒为本次观察，未作为
速度基准。物理 device loss 和浏览器 GPU 运行没有因此获得证明。
