# RT4b：真实 GPU 遍历对照

日期2026-10-07，基线`7ad5cb22`，仍为中位数BVH2。
新增显式ignored GPU测试，不改变生产算法、GPU布局、材质或配方。

## 真实 Metal 结果

[gpu-baseline.log](gpu-baseline.log)：2项通过，Apple M4 / Metal。
4 meshes / 12 instances、2598固定rays，410 hits / 2188 misses / 58合法距离平局 / 143 direct-BLAS hits。
上传实际Prepared triangles／records／texels，辅助ranges／rays／results合并单buffer，保持4 storage槽。

生产`trace_scene`、`trace_blas`、`shadow_scene`与全primitive扫描对照；扫描范围从来源mesh列表
取得，不由BVH叶取得。比较最近距离、重心坐标、prepared/source实例身份；平局枚举合法closest
集合，不强求特定winner。覆盖共享mesh、同centroid、重复实例、负/非均匀scale、薄面、
Opaque／纹理Mask／随机Blend／完全拒绝Mask、轴平行、bbox边界相邻f32与掠射。
另4个简单dyadic f64三角形用例独立锚定GPU距离／重心／miss与maximum。

完整扫描与生产遍历共用`accepted_triangle`，因此主要证明加速结构的跳过／索引／最近命中
合同；没有独立证明全部triangle solver、alpha／sidedness或watertightness。4个f64例也不构成
全几何精度证明。未比较不同builder的Blend随机身份，未加入SAH，未验峰值RSS或GUI p95。

## 复现

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/Cell-RT3e-QA/cargo-target \
CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 \
TMPDIR=/Volumes/App/codex/Cell-raytrace-qa/rt4a/tmp \
cargo test --locked -p render --features pathtrace --lib \
  pathtrace::prepare::bvh_gpu_tests -- --ignored --nocapture --test-threads=1
```

SAH容量、空bin、深度／取消、完整payload、Alpha身份及emitter CDF风险见
[独立只读审计](sah-audit.md)。此段先固定正确性门禁；后续任何重排都需重新执行，
不能用本次中位数结果提前验收SAH。
