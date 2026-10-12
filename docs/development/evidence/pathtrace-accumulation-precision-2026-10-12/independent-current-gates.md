# V05P Observed02 两项硬门独立复核

只读 Root 实际GPU产物、源码封存和固定二进制；本代理不运行GPU/Cargo、不改源码。
详细文件SHA、逐pair结果、实际uniform、scope和预算观察见同名JSON。

## 同一候选源

历史测试bin（render-9617afcac120488d）SHA `9cde103ab5a3322941d8d2813c19f6cea280b500f12c24d6f5dfeb1337bf4cdf`
仍与run的before/after记录一致。镜面固定CLI SHA `f2654c135265e777afb2654b494ad14ba7b7295cdf1e27f04cc664c44d1a7a38`
与预注册记录一致。两二进制中都实际包含完整的Observed02 C4/E8 WGSL字节：
`bbd810a8f8b82be0f4b659655b92de01f38378b4642120a024fccaa89e1582af`／
`a1db68134e1bdba31eff6854d967547ef8087a2433fb586b67b7b9869eaec40d`。
与封存源、实际history-current.wgsl逐byte一致。两个producer的宿主/场景不同，GPU累计数学来自同源。

## 原历史字段零ULP

实际路径为 `neutral-legacy32/v05p-02`，不是建议label v05p-observed-02。
四case×两ABI全8pair：真实raw96=24576B；每记录前80投影=20480B；尾16=4096B。
独立重拼全部raw记录，prefix与current80、tail与comp16逐byte exact；current80与原v7及
归档v8都exact。所有实际uniform仍256B、image16×16/0/256、seed137；原2SPP/count/invalid门保持。

| case | C4 非零comp分量 | E8 非零comp分量 | 全1024分量有穷 | v7/v8前80零ULP |
|---|---:|---:|---|---|
|0|252|252|是|通过|
|1|192|192|是|通过|
|2|201|201|是|通过|
|3 黑HDR|0|0|是|通过|

补偿是真实raw中的独立尾，不从旧raw伪造。这里直接观察的是2SPP残差；
镜面CLI未导出64SPP comp raw，不能声称观察到该图每像素的64SPP尾。

## 原镜面64SPP门

使用既有独立uncompressed EXR reader重新解码两ABI的4096像素，RGB相对原
十进制解析RGB(0.3,0.6,0.9)最大差均 `2.384185793236071e-8`，通过原 `3e-7`。
全alpha1、有穷非负；实际completed/min/max=64、invalid0、pending0，原三错误scope验证。
两ABI EXR SHA都为 `436b3a4c2fe87ae368e99fc78097ccbd68645206d2490df0fd8523192c333350`。
独立重核原gate SHA和完整作者项目文件manifest都未变。
首轮ordinary Kahan失败仍保留；没有把其5.12599945046e-7改成pass。

这认证当前Cell的精确法向镜面端点。旧Cycles producer的原失败仍保留，
不从这项当前Cell通过推导旧Cycles通过，也不授整场无偏或粗糙金属/Principled一致。

## 费用与原quota

Root对pathtrace_job.rs:801仅将旧 `80*1024+VecHeader` 精确断言改成
`ACCUMULATION_PIXEL_BYTES*1024+size_of::<Vec<u8>>()`。native VecHeader24B，
正确值98328B，原错误期望81944B，差正好16*1024B。
生产入口在packing前的admit使用count*size_of::<Pixel>()+size_of::<Vec<Pixel>>()；
真实98328吻合，不是扩大limit。原Err(upload rejected)、pending保留和retry断言没改。
首轮失败job-regression-02保留，第03轮真实Job17通过。

历史八pair fixture_gpu_upper最大421248B，原524288B上限、32768B上传上限未改；
96个实际upload记录均≤32768B。镜面FormalCLI的managed GPU limit仍536870912B，
CPU报告明确whole512Mi/RSS合同仍开放。字段名字physical表示权威managed charge账本，
不是driver全部VRAM；opaque backend与完整CPU lifetime不从这些小场景授通过。

## 结论和未验证

当前Observed02同源两项窄硬门通过，没有发现prefix投影、尾部补偿或费用放宽。
本代理的工作是独立artifact复核，不是重复执行GPU。4source性能/8seed比较未跑；
Native/Web和整个RT0–RT9仍由各自实际门决定，不能从这两项通过推出总计划完成。
