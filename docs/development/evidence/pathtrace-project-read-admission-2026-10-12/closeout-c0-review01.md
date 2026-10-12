# C0 既有源与验收证据复核

16RS中15项SHA与v06a21 final-source01精确相同；唯一lib.rs变化是Root记录的两个相邻pubuse块顺序互换。独立核同一pubuse块多重集及删除这些块后的全文一致，无type/statement/shader/input变化。旧源记录与格式差异都保留，不把旧binary声称成最终格式binary；C1负责最终格式源编译。

封存CLIbinary SHA重算一致。Root历史/emissive/pendingcancel三项各实际1test通过、exit0，原日志SHA一致。镜面两ABI原64²/64SPP gate3e-7独立重算maxAbs2.384185793236071e-8，image/reportSHA、counts/invalid/pending/validation一致，源project全部files仍与preregister一致。owner-review01无未解决阻断；11Missing继续开放。

C0可按“V06a2.1 knownread基础”独立收束，格式源由C1补编译，不重跑全GPU/344/901。不得声明完整Loader/JSON/privateRSS或原RT0–RT9完成。Reviewer只读/记录，未修改source、未Cargo/GPU。
