# HDR 贴图显示

[image_decode](../src/image_decode.rs) 的 `preview_from_rgba16f` / `preview_from_texture_mip`
将规范贴图生成可丢弃的 `ImagePreview`。它们不访问项目、文件系统、权限或作者会话；
Host 在安装前核实资源精确身份、权限和迟到回执，参数中的 Asset/Revision 只是显示标签。

## 显示算法

固定 profile 为 `reinhard-srgb-v1`：有限线性 RGB → EV（[-24,24]，默认 0）→ Reinhard → sRGB 字节。
负 RGB 仅在派生显示中夹到 0；straight alpha 线性夹到 [0,1]，不应用 EV/gamma。
源 little-endian half 数据不变。任何通道出现 NaN/Infinity（含 alpha），均在分配显示数组前拒绝。
逐 half 像素直接写 RGBA8，不创建输入尺寸的 RGB32 中间副本。
缩略图仍是既有字节空间缩放，不宣称线性 HDR 重采样，也不替换保存的 Texture。

## 内存与取消

先用 `estimate_rgba16f_preview`、尺寸和 `HdrPreviewResidency` 准入，显示前重查实际容量。
保守峰值为：源驻留 + 规范解码驻留 + 完整 RGBA 显示 + 两倍预览/缩略图 + 64 KiB 元数据/临时空间。
不提高原有 256 MiB、64M 像素及边长限制；零源声明、解码容量不足、溢出或非法 EV 均拒绝。

`source_blocks_bytes` / `decoded_capacity_bytes` 由 Host 如实申报，涵盖 Vec/Arc 容量、
头部、映射和动态字符串，或另作 Host 预留。固定 64 KiB 不覆盖任意 Host 堆、分配器或进程 RSS；
`admitted_peak` 只是调用方准入额度，不是全局预算或授权凭据。

工作前、每 1024 个校验/显示像素及缩略图/Arc 转换前后检查取消。
图像库缩略图调用内部不能逐行取消，返回后若检测到取消则丢弃全部中间输出。
RGBA8 入口保持 EV0 原行为，拒绝 HDR EV 请求；普通文件图像的旧 HDR 回退不用于规范 half 入口。

## 验证入口

```bash
cargo test --locked -p asset_preview image_decode --lib
```

检查有限值、EV、容量/溢出与取消；纯 CPU 验证不代表真实窗口或浏览器显示已验收。
