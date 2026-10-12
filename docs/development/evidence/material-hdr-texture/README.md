# 正式半浮点 Texture、来源转换与通用上传

基线 `3eb24e1d`。本段扩展现有 baseline-1/v1 Texture，不改变 RGBA8 含义。
正式环境引用、Texture HDR 显示、HDR SourceRecord 与 RenderRecipe 作者入口仍未完成。

## 格式与来源

`Rgba16Float` 为 little-endian、8字节完整像素、TopLeft、有限 IEEE binary16。
单份 typed payload 区分 RGBA8 与16F，所有使用 role 的 span 在 direct／borrowed／proven 校验及
解码中检查。格式驱动输出预算与实际40字节 mip header计账；1GiB总像素、4MiB块等限额保持。
RGBA8 的指纹、字节和 sRGB／linear 双视图保持；16F 使用独立线性 representation 与 GPU view。

工具以显式 `cell.environment-hdr-rgba16f-v1` 档案转换 RGBE／half或float EXR：
RGB as stored radiance、A discarded，Rec.709/D65解释和缺primaries警告明确。
量化使用nearest-even，负零/subnormal保持，>65504、负RGB及非有限值拒绝；不clamp或tone-map。
alpha与数值量化损失进入现有 ImportReport，原来源完整保留并核SHA。
EXR有界预检、按块工作集准入、Sink前全图数值验证、取消及Sink摘要均在既有端口内执行。

## 实际验证

- HDR格式10项，cell_3d lib97项／2忽略；缓存23项，授权资源快照19项通过。
- Render普通lib202项／22忽略通过；该筛选含既有实际GPU测试，不能称全部纯CPU。
- Metal HDR 3项最终通过，包含8n+4额度尾数、12／20字节与混合RGBA8/16F任务。
  真实shader load/sample验证大于1、负值、subnormal及奇数宽多mip；保活、共享、adoption和放弃帧重试独立检查。
- 旧RGBA8材质与FX定向Metal各1项通过。
- Root重建CLI后，两项旧pose/static的PNG和配方共四文件逐字节相同；Arena152项／15忽略通过。
- Native转换累计78项独立测试通过、1既有忽略；最终HDR转换14项通过，half有限值与中点穷举2项在lib内。
- App图片入口提前明确拒绝不支持的HDR，pure admission及现有图片suite11项通过。
- 共享wasm编译、feature-off编译、格式／转换wasm测试构建通过。

实际浏览器测试会话未启动：匹配工具已安装，但隔离Chrome及官方headless shell的
DevTools port／pipe均启动失败，零browser测试执行。原始错误日志保留；Mac另已确认锁屏。
不会据此声明浏览器或WebGPU通过。正式项目发布测试2项通过：真实RGBE／half+float EXR候选的必要像素块经原staging／单图发布，
  Blob读取／typed证明／复制和资源包／保存／可写与只读重开一致；预算／取消／Sink失败不发布部分资产。
  仅Texture引用块发布，来源SHA在Host核验；HDR ImportRecord持久化仍未接入。

## 审查修复

- UploadScheduler原4字节循环会在HDR尾数4–7字节撤掉既有计划；改为按source copy quantum
  选择任务，提交此前工作且允许RGBA8使用4字节尾数。原BudgetTooSmall失败及最终GPU日志均保留。
- App和Arena的RGBA8-only材质／图像消费者在像素预算及读取前明确Unsupported，携来源身份。
- RLE第三方实现可能越过expected后继续扩展；预检以无分配token扫描核每步和最终actual输出长度。
- PIZ固定表经锁定库实测Code32／SmallVec24，上界1,712,144字节；新增2MiB独立固定reserve，
  原总working limit保持。真实压缩PIZ与恶意RLE/Sink0回归已通过。

## 证据与限制

原始日志、RGBA8兼容证明、Metal结果及只读审查在
`/Volumes/App/codex/Cell-raytrace-qa/rt5/hdr-textures`；codec结果在 `rt5/hdr-codec`，
浏览器原错误及工具在 `rt5/browser-tools`，图片门禁在 `rt5/hdr-image-admission`，
正式项目链条在 `rt5/hdr-project`（均属于同QA根）。

通用GPU上传支持16F；现有材质／FX用途和图片查看器仍明确不支持，不自动赋予albedo／normal／alpha语义。
环境来源档案不等于通用RGBA EXR无损导入。解码器工作集是保守估算，不是逐次allocator硬拦截。
正式HDR SourceRecord、作者环境引用／配方、实际HDR图片显示、浏览器GPU与Native交互仍由后续阶段完成。
