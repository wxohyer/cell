# M6C3d Scene Animator 外部 Task（源码候选，待中心验收）

显式 `cell.host.animator.task.v1` 沿原 BoundObject Animator/BindingId。read_seconds 与
seek_seconds 各一真实 owned Task，Invocation/None epoch，保守 Write effect、不伪装同步
Function。read零输入/一个Number输出，能力恰animator.get_phase；seek一个Number输入/
零输出，能力恰animator.seek；无parameters/errors。旧同步Builtin和旧profile保持原规则。

宏显式guest/profile生成原真实TaskFactory：`ctx.animator_read()` 或
`ctx.animator_seek(seconds)`，实际SDK请求后等待原父typed回执，随后原Task再poll Ready。
SDK复用私有有限Number工作/计费机制，能力来自本次真实spec，不自行生成目标或授权。
new raw section `cell.blueprint.functions.raw.host.animator.v1`/CELLBAF1，与progress及公开
Number各自分离。原四种profile字节不改变、不增加imports。

cell_host_step 的 request24 为seq1/op4Read|5Seek/value:f64/reserved0，reply16为seq1/
status0..6/value:f64；父transport token32不进入guest。read请求正零，成功回复为有限归一
实际sample.seconds；seek请求有限归一，成功ACK正零。SDK不猜clip duration或clamp，父
SceneHost沿原严格[0,duration]校验并保留原playback的速度/循环/周期/播放状态。父系统
失败不可被guest成功/Business覆盖，原deadline/fuel/取消/信用生命周期由唯一平台监督器
保持。接口同public Number typed handshake，但op/metadata/profile/原始记录均独立。

关键边界：B2b LibraryObjectContext只是短借用proof，不能跨await保存。Runtime在原Task
allocation/ticket处创建私有owned identity capture，预算预留后保存完整plan/source/code/
object/BindingId/Run/Owner/Instance/call，实际VM挂起后才签发无构造器opaque permit。
每次到父safe point重新检查这些身份并构造短借用context；App只在本次callback内调用原
SceneHost。只允许Ready Scene Owner+Scene endpoint，Prefab拒绝；seek前checked预留
caller/global epoch，callback后即使Err也失效；场景advance继续原全局Query失效。

真实SDK fixture是`animator_guest` cdylib，库org.cell.probe.animator_host，命名空间
bac86097-548c-4c17-8729-07649d97ec24，entry0 read_seconds/entry1 seek_seconds，唯一
数据key seconds。`animator_vectors`输出父sample .25与seek .75的独立typed request/reply/
final wire hex，不调用guest continuation，也不冒充真实Scene来源验证。

本源码候选不运行Cargo/应用。中心先执行SDK --test animator_host、原public_number_host/
host_task/raw goldens与wasm32；再正式封包同guest供真实Native helper/Chrome Worker，
最后运行两实际Animator的正式Scene作品、撤权/范围/一次副作用、完整作者不变和冷重开。
