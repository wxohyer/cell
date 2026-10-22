# 固定合字测试字体

此目录仅用于 `cfg(test)` 字体后端回归，不注册为产品字体，也不替换现有资源。

- 字体：[Noto Serif Regular](NotoSerif-Regular.ttf)，保持上游原件不变。
- 上游：[notofonts/noto-fonts](https://github.com/notofonts/noto-fonts)，固定提交
  `88da0baa7d1054eca186edb439c97449bfe7b8dd`。
- 原路径：`hinted/ttf/NotoSerif/NotoSerif-Regular.ttf`。
- [固定原件](https://raw.githubusercontent.com/notofonts/noto-fonts/88da0baa7d1054eca186edb439c97449bfe7b8dd/hinted/ttf/NotoSerif/NotoSerif-Regular.ttf)。
- 文件大小：616196 字节；SHA-256：
  `c8f669ceb2c9c60ccf55198b305e08a997ffca79a38cc7eeb551e643cbe66505`。
- 版权：Copyright 2018 The Noto Project Authors；完整 SIL Open Font License 1.1
  见 [OFL.txt](OFL.txt)，从同一提交的根 `LICENSE` 原样保存。

该字体用于明确支持标准 `fi` / `ffi` 的真实 OpenType 回归。产品 Inter 字体默认
不形成这些合字，因此不能用它的输出 glyph 数作为通用合字预期。
合字簇合并还用于触发 HarfRust 的实际正操作预算耗尽；预算失败必须拒绝部分输出，
后续正常 shaping 与缓存复用必须恢复干净。

字体通过仓库现有 `*.ttf` Git LFS 规则保存；运行测试前必须实体化此文件。
独立 C HarfBuzz 的实际核验结果和本候选测试结果由阶段验收记录报告，此说明不代替执行证据。
