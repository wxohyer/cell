# V06a2.1 Project读取端口与Native有限FD reader交接

基线f33f4c28，唯一所有权文件read_admission.rs/lib.rs/README；source镜像和SHA见同名JSON。没有改App/cache/Store/Open/Registry/Publisher/DB/remote_http，没有GPU或提交。

## 实现

- opaque Clone Arc handle只包装caller既有Arc，same_handle按真实Arcptr，无calleridentity字符串，无perreadBox、Ledger、Project权限或Missing清除。
- ProjectReadAdmission是portable Send+Sync纯numeric合同，三phase ProviderControl/WorkspaceManifestBytes/HeadBytes，typedCopy error Overflow/BudgetExceeded/Unavailable。
- Native Some先metadata拒已知specialpath，UnixO_NONBLOCK避免FIFO替换在open前阻塞，再FDmetadata.is_file；正常regularfile n转换/checkedcontrols/原inputcap，先portreserve再try_reserve_exact+capacity复核+初始化exactread。1byte stackgrowthprobe与末FDmetadata/modified检查，不read_to_end。
- Manifest不新增64Ki限制；Head可传原64Ki policy。None直接原fs::read，原cap后检查由原caller保持。IO/Admission/InputCap/AddressSpace/Allocation/Grown/Truncated/MetadataChanged/Capacity/NotRegularFile均typed，不能误作JSON/future资格。

## 实际检查

Final03仅libread_admission模块9CPU通过/0失败/0ignored/171filtered，实际临时文件全部Q/v06a21/tmp。包含exactquota/+1拒绝、quota前readhook不执行、overflow/addressspace前port不执行、真实FD增长/截断/同长mtime更改（无sleep）、None byteseq、Manifest>64Ki raw、Head64Ki exact/+1、目录/FIFO拒绝、actualArc identity和便携trait。Wasm32 libcheck、fmt/diff/docs通过。

01初编译失败是新StoreErrorCode BudgetExceeded的remote_http exhaustive调用方缺口，Root独立修复；保留原log。02旧8测试通过但附带integration筛出0不当验收；03增加第9metadata回归，源收据对应最终代码。Cargo全部结束，rt5target已释放。

## 剩余界限

所有portcallback由调用方在owner锁外调用；本helper没有owner锁。Portadapter/Handle控制heap由caller在Arc创建前计，不由端口内建立新金额authority。Reader只声明原N和已知value控制，不授serde树、catalog/session、IO/allocator私有堆、Future/drop/JS尾或全RSS。Metadata复核也不代替原Project身份/权限/版本/hash事务规则。

Root负责其它Owner接线、正式CLI/Native/Web/GPU与同版完整门。原512Mi预算和11Missing均未被本基础模块关闭。
