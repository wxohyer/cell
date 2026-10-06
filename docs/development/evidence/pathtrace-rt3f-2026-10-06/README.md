# RT3f 功率估计与光源选择

2026-10-06，基线 `781b4dca`，macOS Apple M4／Metal。本段仅改变 proposal；
保留 BSDF、实际 radiance、几何面积 PDF、MIS 与显示变换。

## 合同与预算

Point／spot／rectangle／双面发光三角形采用各自单位的功率估计；环境和方向光以场景包围球
的投影面积作旋转无关 proxy。带 range 的解析灯仍以未截断值估计，未计算完整空间可见性。
发光纹理每面固定 4×4 面积分层，沿用生产 UV、linear RGB、LOD0 min-filter 与 Mask／Blend alpha。
估计可能漏掉亮点，因此每灯保留 5% 均匀混合；全零估计全均匀。实际 f32 CDF 差值作为 PDF。
有效 HDR 与已声明灯之间保留各 2% 支持，运行时倍率同步更新 NEE 和续射命中 PDF。
关闭环境概率 0，无灯概率 1，黑 HDR 的 fallback CDF 不算真实功率。

功率归一化在 f64，GPU 只读两个比例。Parameters 15×vec4、240 字节；仍为四个 storage
binding。16 个估计点不创建数组，权重沿用既有 lights×f64 临时预算，上限未提高。
输入摘要和算法档案更新，旧快照严格拒绝。有效 HDR 乘积或旋转和溢出在第一次上传前拒绝。

## 实际 GPU 与 CPU 回归

- 生产 shader 与真实 prepared buffers，25 次 dispatch，每次 8 seed×8192 samples。
  rectangle／Opaque／Mask／Blend／双面发光，HDR 旋转、倍率 0/.01/1/100、2% 两端下限。
  实际 sample PDF 与环境／发光命中 PDF 相配；最大相对差约 3.6e-7，完整面积 PDF 不含 coverage。
- 稀疏 64² 纹理的全部 16 个估计点漏掉亮 texel，估计 local power=0；GPU 实际能读取亮点，
  有效 HDR 下仍保留 2% emitter 类别。它验证支持，不证明有限样本一定看到每个亮点。
- 4 项 CPU 回归检查解析单位、black HDR、UV／alpha、取消、整体尺度与 point 强度平方缩放，
  以及 200,000 个灯、极端强度下实际 f32 CDF 的严格正质量和解析灯前缀。
- Job 回归验证上传前拒绝组合溢出；原有 mirror、primary mip、guides、receiver 与作业状态保留。

Job 16 项、Arena 普通 79 项、显式 Native 5 项通过；Native 两个 binary、feature-off、
root／Arena wasm、格式／依赖／文档分别记录于[原始日志清单](check-results.json)。
首次 CPU fixture 有 Rust 字面量／WrapMode 拼写错误，首次溢出测试被上传准备的早返回绕过；
均已修正，原始错误保留。新检查现在在 pin／upload 前执行，旋转和溢出也有真实 Job 回归。

## 前后图像测量

固定原始 Cornell 与 Rover／HDR 输入、128²、16／64／256SPP 各 8 seed，
各算法各自 1024SPP seed701 参照；不开 OIDN、stage、catcher。基线是 HEAD 独立 archive
构建，未切换或重置用户工作树。运行程序串行处理，两边源摘要与执行 binary 摘要留证。

有限参照和两个参照的平均不是物理真值。比较项为线性 HDR 的逐像素跨 seed 方差、
图像均值 SEM、各自及共同参照 MSE；不以显示 PNG 亮度、单张漂亮样本或总 wall 时间证明无偏／性能。
统计程序预先固定 64SPP seed81 的四张原始 PNG，不裁切、改色或重采样。

100/100 次出图与 capture 合同验证成功，来源与运行期间二进制摘要保持。
[完整运行清单](manifest.json)、[测量结果](quality-measurements.json)、
[运行程序](run-quality.py)、[统计程序](measure-quality.py)与[逐字节检查](paired-channel-equality.json)
分开记录。128² 是本轮固定量化分辨率，不据此宣称高分辨率细节或运动闪烁。

| Rover 全图线性 RGB，8 seed | 16SPP | 64SPP | 256SPP |
| --- | --- | --- | --- |
| 逐像素跨 seed 方差变化 | -60.0% | -39.9% | -15.1% |
| 相对各自 1024SPP 参照的逐 seed MSE 变化 | -59.3% | -35.3% | +1.8% |
| 配对全图平均亮度差（当前−基线） | -.000352 | -.0000651 | -.0000267 |
| 配对差的 SEM | .000208 | .0000976 | .0000221 |

均值差均小于 2 SEM，但 8 seed 和有限参照不能证明无偏；256SPP 的自身参照 MSE 有小幅增加，
不能宣称所有误差单调改善。Rover 24 对 albedo／normal 文件逐字节相同；Cornell 24 对
beauty／albedo／normal 以及 1024SPP 参照完全相同，其无 HDR 类别且同类型发光面的比例不变。

| 64SPP seed81 原始输出 | 基线 | 当前 |
| --- | --- | --- |
| Cornell | ![Cornell baseline](cornell-baseline-64.png) | ![Cornell current](cornell-candidate-64.png) |
| Rover | ![Rover baseline](rover-baseline-64.png) | ![Rover current](rover-candidate-64.png) |

共用材质球 512²260SPP 的新配方重放，PNG 和 raw beauty／guides 全部逐字节相同，
也与 RT3e 对应输出完全相同：[核对结果](common-replay-equality.json)。
这验证选光改动没有改变该无 HDR、固定面光 fixture；没有消除与 DropMesh 的显示亮度差。
旧 RT3e 配方明确拒绝、未生成 PNG；不通过改写旧算法标识伪造兼容。

独立 Native QA bundle 实际启动，但 Computer Use 两次读取超时；Chrome Native 控制正常。
[进程调用栈](native-startup-sample.txt)显示主线程在 `AssetCatalog::scan → read_dir → open` 等待，
尚未进入 GPU 创建。已登记后续资源发现修复；运行中的进程不是 GUI 点击／显示验收。
Native GUI、Cell Web、其它设备仍需独立验收；
外部 DropMesh 的同场景结果沿用 [RT3e 实测](../pathtrace-rt3e-2026-10-06/README.md)。
