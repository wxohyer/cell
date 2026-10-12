# Material32 v8 历史 producer

这两个只读 fixture 是从实际 GPU 验收归档 `full-acceptance-nan-fix-01` 原样提取的
Material32 v8 producer；原 Pixel80 与旧输入身份保持。它们不是当前 Pixel96 candidate。

- Compact4 原 SHA256：`2588986c6b68d26d3eff8abb80697f40e3c3daa441442f3f84c8f81691d43b93`
- Extended8 原 SHA256：`01b9da547ef29b4c601063dae9c05dfab5ee0571b8fc44bb2c52089f292e5119`
- 来源：`/Volumes/App/codex/Cell-raytrace-qa/rt6/clearcoat-render/neutral-legacy32/full-acceptance-nan-fix-01/{Compact4,Extended8}-current.wgsl`

测试每次执行原 SHA pin；候选源从正式 shader composer 读取，并单独封存源和摘要。
历史数值门仍逐位比较 candidate 的前 80 字节，新增补偿单列，不改旧 raw/hash。
