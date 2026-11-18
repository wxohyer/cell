//! 冻结前缀的计数需求。只返回原作业划拨量，不创建或复制Cold预算。
use super::*;

pub(crate) struct PrefixAmounts {
    pub(crate) encoding: BudgetAllowance,
    pub(crate) logical: u64,
    pub(crate) refs: u64,
}
fn add(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b)
        .ok_or_else(|| budget("prefix allowance addition overflow"))
}
fn mul(a: u64, b: u64) -> Result<u64> {
    a.checked_mul(b)
        .ok_or_else(|| budget("prefix allowance multiplication overflow"))
}
impl PrefixAmounts {
    pub(crate) fn measure(rows: &[WalReservation]) -> Result<Self> {
        require(rows.len() <= 256, "projection prefix row bound")?;
        let mut out = Self {
            encoding: BudgetAllowance::default(),
            logical: 0,
            refs: 0,
        };
        // rows、carrier、聚合Arc列表都由同一个原job付费。这里包含一次完整
        // 捕获和两次聚合；原pending reservation并未因派生Ready而耐久退休。
        let carrier = mul(
            rows.len() as u64,
            add(
                std::mem::size_of::<WalReservation>() as u64,
                std::mem::size_of::<Arc<ProjectedEvent>>() as u64,
            )?,
        )?;
        out.encoding.work = carrier;
        out.encoding.stage = carrier;
        let mut retained = 0;
        for row in rows {
            out.logical = add(out.logical, row.logical)?;
            out.refs = add(out.refs, row.refs_upper())?;
            let upper = add(row.resident, row.metadata)?;
            retained = add(retained, upper)?;
            // 所有行将进入最终聚合map；上界包含batch的payload，保守覆盖metadata
            // 和原legacy merge政策。缺失行不能用未生成的objects作为实际计数。
            // owning对象不多于typed refs；新Index/State/Frame不添加ledger facts。
            // legacy policy还含ledger单独一项，不能只以refs替代整项上界。
            let aggregate_legacy = add(
                mul(row.refs_upper(), 2 * 256)?,
                mul(row.objects().ledger_facts.len() as u64, 128)?,
            )?;
            let aggregate = upper.max(aggregate_legacy);
            // WalJob先逐行聚合；交PreparedPublication时再生成一份owned batch。
            // 两份聚合map与cached event map会并存，Ready行也不能省略这两次
            // work/stage与resident。upper包含payload，只作为每份完整metadata
            // 容量的保守上界；不把共享Arc payload误称为实际重复编码。
            let aggregate_passes = mul(2, aggregate)?;
            out.encoding.work = add(out.encoding.work, aggregate_passes)?;
            // 两次聚合都做incoming hash/交叉检查；按每行上界相加也覆盖
            // 最后去重后的整batch clone，不重扫旧target或借原metadata余量。
            let compatibility = ObjectBatch::compatibility_work_upper(
                row.refs_upper(),
                row.refs_upper(),
                row.logical,
            )?;
            out.encoding.work = add(out.encoding.work, mul(2, compatibility)?)?;
            out.encoding.stage = add(out.encoding.stage, aggregate_passes)?;
            out.encoding.resident = add(out.encoding.resident, mul(2, upper)?)?;
            out.encoding.work = add(
                out.encoding.work,
                std::mem::size_of::<ProjectionSource>() as u64,
            )?;
            if row.projected().is_some() {
                continue;
            }
            let facts = row
                .facts()
                .ok_or_else(|| invalid("deferred row missing original facts"))?;
            let commitment = row
                .commitment
                .as_ref()
                .ok_or_else(|| invalid("deferred row missing commitment"))?;
            out.encoding = out.encoding.checked_add(commitment.codec)?;
            let weight = retained_reservation::batch_retained_weight(&facts.objects)?;
            let legacy = add(
                mul(facts.objects.objects.len() as u64, 256)?,
                add(
                    mul(facts.objects.refs.len() as u64, 256)?,
                    mul(facts.objects.ledger_facts.len() as u64, 128)?,
                )?,
            )?;
            let original_merge = legacy.max(weight.metadata_bytes);
            let steppers = mul(4, IndexProjectionStepper::retained_upper()?)?;
            let refs_bytes = mul(
                commitment.typed_ref_upper,
                std::mem::size_of::<ObjectRef>() as u64,
            )?;
            // owned reservation逐ref校验+最终metadata；refs临时Vec和Arc slice
            // 另列。upper是接受前的retained峰值承诺，覆盖实际最终metadata。
            let kernel = EventProjectionKernel::metadata_upper()?;
            let work = add(
                add(original_merge, steppers)?,
                add(kernel, add(upper, mul(2, refs_bytes)?)?)?,
            )?;
            let stage = add(
                add(original_merge, steppers)?,
                add(kernel, add(upper, mul(3, refs_bytes)?)?)?,
            )?;
            out.encoding.work = add(out.encoding.work, work)?;
            out.encoding.stage = add(out.encoding.stage, stage)?;
            out.encoding.resident = add(out.encoding.resident, upper)?;
        }
        require(
            out.logical <= 64 << 20 && retained <= 64 << 20,
            "projection original prefix capacity",
        )?;
        // 输入队列的64MiB约束不等于作业驻留上限：两份聚合metadata加缺失行
        // 输出最多预留3*retained<=192MiB，从同一Cold Resident轴划拨，
        // publication的原4MiB floor另由父级同一次take_pair锁定，不增额度。
        // quota不是encoding：普通发布按实际refs锁定原maintenance slice；
        // Coverage/SaveTail直接复用既有配额根，不能预支131328份quota额度。
        Ok(out)
    }
}
