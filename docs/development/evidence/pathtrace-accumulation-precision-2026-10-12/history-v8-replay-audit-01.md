# V05P 首轮历史 GPU 新增 v8 回放差异审计

本审计只读 Root 的实际结果，不执行GPU。首轮run仍为failed，完整失败verdict与test source已复制封存。

原v7→candidate8pair全部 exact；candidate与原full-acceptance-nan-fix-01 archived current Pixel80也8pair exact。
56个原scene/uniform二进制（C4每case5，E8每case9）全部逐字节相等。

新增v8回放仅case0两ABI差异：pixel125 sum.b分别0.03143392875790596与0.03143392503261566，
pixel136 sum.g分别0.16048811376094818与0.16048812866210938，各1ULP；其余字段不变。
两ABI first sweep candidate也与原archive exact；新增v8 first sweep已有3 sum-word差异，
因此不是candidate第二次补偿累计造成。

新增prototype_dispatch沿旧opaque_constants仅传THIN=false/COAT=false。v8原四override是
THIN、COAT、SOLID(defaultfalse)、ADVANCED(defaulttrue)。它让回放ADVANCED=true，
而正式neutral Job从checked PreparedScene选择ADVANCED=false，SOLID默认false。
代码出处为tracer.rs::TraceTransportSpecialization::{for_prepared,constants}，
prepare.rs::has_advanced_surface，material-composition.md原静态neutral边界；历史git02e70ec2
同一OPAQUE tuple可核。源SHA pin正确，新增回放specialization不等价。

建议只将新增v8 replay补齐原正式neutral参数（四override=false），并CPU核实Naga实际
override resolved false。原v7 pipeline和原门不改，旧source/hash不改，candidate shader不改。
正确回放须由Root新fresh label实际执行后授通过；不能将首次failed改为passed。
