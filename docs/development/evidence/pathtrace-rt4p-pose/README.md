# RT4p：有界姿态配方与真实 CLI 回放

基线`7f6a2b78`。新增独立Native作业快照`cell.render_job_pose_snapshot`／v1，保持
`cell.render_job_snapshot`／v1的原始九键及静态字节解释。不是Project资源迁移，也没有历史转换。
旧程序会明确拒绝新schema，不能把姿态数据作为未知参数忽略。

## 参数与资格

`instance_pose.description`为固定`source-order-absolute-f64-v1`，1–256项稀疏override，
严格递增唯一`source_ordinal`；索引对应冻结后、已组合stage的TraceScene实例序，不是TLAS顺序
或持久Entity ID。`world_f64_bits`保留列主序4×4原始f64，每词16位小写hex；拒绝非有限、非affine、
非法长度、重复键／序号、unknown字段／profile。Source count与ordinal在完整loaded序列上验证。

配方同时保留基础prepared SHA与effective prepared SHA。读取先验证源文件／工具／import／HDR
凭据与基础SHA，再构造完整source-order worlds与预算化candidate，核对effective SHA。
origin／相机不重fit。矩阵不会从GPU f32反推；sealed pair把原始描述与候选绑定。

保留256KiB文件及2MiB typed metadata额度；完整worlds的128N＋Vec header另行准入，与candidate
scratch重叠。shared pair私有inner Arc与随clone的header lease，额外Arc/CpuOwned开销本机24B
在分配前准入；不将含Budget的CpuOwned注册keeper，避免循环。最后alias释放后退款。

CLI增加`--instance-pose FILE`，可与普通source选项建立新desired配方，不能覆盖`--recipe`。
desired artifact可在GPU之前冻结；PNG／NPY／performance发布前实际Job applied canonical digest
必须等于冻结候选。材料patch仍由原参数另行资格，姿态CPU时间单独报告并从other扣除。

## 验证

- [最终Arena](arena-cpu-final.log)：144通过／14默认忽略，含本模块新增8项CPU。
- [默认integration CPU](pose-integration-cpu-02.log)：2通过／1硬件项忽略；位模式、schema互换、
  tamper、源／owner、256KiB／2MiB、取消／预算／shared header及最终退款。
- [最终实际GPU](pose-gpu-02.log)：1通过，Apple M4／Metal，EXACT4／EXACT8 × Cornell／Materials，
  64²4SPP同seed，原／重开配方Raw、guides、samples及真实内存PNG逐bit相同。
- [CLI真实姿态出图](pose-cli-01.log)与[最终重放](pose-replay-final.log)：Materials256²16SPP／8槽／
  seed81，保存PNG、pose配方和线性数据。[最终证明](final-proof.json)确认PNG／配方／四NPY
  逐字节相同；另确认M44旧Rover静态PNG／配方仍字节相同。
- [Native构建](headless-build-final.log)、[wasm编译](arena-wasm-final.log)通过。Native pose I/O不因此
  视作浏览器入口已接通；本段无窗口／GUI TRS验收、屏幕时间或refit性能结论。

![真实CLI姿态图](pose.png)

首个球采用负／非均匀缩放与平移，实际显示为较高椭球；Raw16SPP仍有明显颗粒。
这证明真实输出与重放，不表示物理算法真值或整套参考材质能力完成。

## 审查与修复

[格式预审](pose-format-review.md)、[重放入口审计](replay-review.md)与
[实施审查](pose-implementation-review.md)分列源码／运行证据。审查指出并修正共享Arc漏计24B
及canonical hash后的取消检查；没有增加额度或放宽矩阵条件。
[初次Arena](arena-cpu-01.log)有2项旧asset读文件测试因TMPDIR目录未就绪失败；显式建立任务
tmp后按同额度重跑通过。新测试临时文件均受任务TMPDIR约束。

完整可控生成物在`/Volumes/App/codex/Cell-raytrace-qa/rt4p/`，源码／正式证据按仓库约定保存。

```bash
headless --scene materials --instance-pose materials-pose.json --size 256 --spp 16 --seed 81 \
  --buffer-abi extended8 --write-recipe pose-recipe.json --capture-npy pose-capture --out pose.png
headless --recipe pose-recipe.json --out replay-pose.png --capture-npy replay-pose-capture
```

CLI例子的路径应指向任务生成目录并使用新文件，程序不覆盖已有输出。GUI的请求失效、异步worker、
旧图匹配、光栅对照和持久作者Command仍需后续接入；整体授权工作继续。
