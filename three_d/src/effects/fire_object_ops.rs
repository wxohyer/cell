//! 无窗口烟火对象操作。调用方负责分配未用过的身份并将候选通过特效命令提交。
use super::{
    EffectAsset, FireObject, FireObjectKind, FirePreset, FireSimulationDefinition,
    MAX_FIRE_OBJECTS, ops,
};
use crate::asset::LocalId;

/// 在特效中追加独立模拟，保留已编辑系统及其内部对象。
pub fn add_preset(asset: &mut EffectAsset, preset: FirePreset) -> Result<usize, String> {
    ops::add_system(asset, ops::SystemTemplate::FirePreset(preset))
}

/// 向当前模拟添加对象，返回该模拟内的索引。
pub fn add(sim: &mut FireSimulationDefinition, object: FireObject) -> Result<usize, String> {
    if sim.objects.len() >= MAX_FIRE_OBJECTS {
        return Err(format!("每个烟火模拟最多容纳 {MAX_FIRE_OBJECTS} 个对象"));
    }
    if sim.objects.iter().any(|o| o.id == object.id) {
        return Err("烟火对象标识重复".into());
    }
    let index = sim.objects.len();
    sim.objects.push(object);
    if let Err(error) = sim.validate() {
        sim.objects.pop();
        return Err(error.to_string());
    }
    Ok(index)
}

/// 复制到同一模拟。力场保留目标，发射器副本继承原发射器关联的局部力场。
pub fn duplicate(
    sim: &mut FireSimulationDefinition,
    index: usize,
    id: LocalId,
) -> Result<usize, String> {
    let mut copy = sim.objects.get(index).ok_or("找不到烟火对象")?.clone();
    let previous = std::mem::replace(&mut copy.id, id.clone());
    let suffix = " 副本";
    while copy.name.len() + suffix.len() > 128 {
        copy.name.pop();
    }
    copy.name.push_str(suffix);
    let emitter = matches!(&copy.kind, FireObjectKind::Emitter(e) if !e.burst_mode);
    let mut draft = sim.clone();
    let index = add(&mut draft, copy)?;
    if emitter {
        for object in &mut draft.objects {
            if let FireObjectKind::Force(force) = &mut object.kind
                && let Some(targets) = &mut force.targets
                && targets.contains(&previous)
            {
                targets.push(id.clone());
            }
        }
        draft.validate().map_err(|e| e.to_string())?;
    }
    *sim = draft;
    Ok(index)
}

pub fn delete(sim: &mut FireSimulationDefinition, index: usize) -> Result<(), String> {
    if index >= sim.objects.len() {
        return Err("找不到烟火对象".into());
    }
    let object = sim.objects.remove(index);
    if matches!(object.kind, FireObjectKind::Emitter(_)) {
        sim.detach_emitter(&object.id);
    }
    Ok(())
}

/// 爆发源不再提供持续发射区。移除定向关联时保持空目标集，不扩大为全场。
pub fn set_burst_mode(
    sim: &mut FireSimulationDefinition,
    index: usize,
    burst: bool,
) -> Result<(), String> {
    let object = sim.objects.get_mut(index).ok_or("找不到发射器")?;
    let FireObjectKind::Emitter(emitter) = &mut object.kind else {
        return Err("当前对象不是发射器".into());
    };
    emitter.burst_mode = burst;
    if burst {
        emitter.emission_window = None;
        object.motion = None;
        let id = object.id.clone();
        sim.detach_emitter(&id);
    }
    Ok(())
}

/// Use the complete author document for edits that can change emitter identities.
fn edit_in_effect<T>(
    asset: &mut EffectAsset,
    system: usize,
    index: usize,
    edit: impl FnOnce(&mut FireSimulationDefinition) -> Result<T, String>,
    remap: impl FnOnce(&mut EffectAsset, super::ForceEmitter),
) -> Result<T, String> {
    let mut draft = asset.clone();
    let owner = draft.systems.get_mut(system).ok_or("烟火系统不存在")?;
    let system = owner.id.clone();
    let simulation = owner.fire_mut().ok_or("不是烟火模拟")?;
    let object = simulation
        .objects
        .get(index)
        .ok_or("烟火对象不存在")?
        .id
        .clone();
    let value = edit(simulation)?;
    remap(&mut draft, super::ForceEmitter::Fire { system, object });
    draft.validate().map_err(|error| error.to_string())?;
    *asset = draft;
    Ok(value)
}

pub fn duplicate_in_effect(
    asset: &mut EffectAsset,
    system: usize,
    index: usize,
    id: LocalId,
) -> Result<usize, String> {
    let new = id.clone();
    edit_in_effect(
        asset,
        system,
        index,
        |sim| duplicate(sim, index, id),
        |draft, old| {
            if let super::ForceEmitter::Fire { system, .. } = &old {
                draft.copy_emitter_target(
                    &old,
                    super::ForceEmitter::Fire {
                        system: system.clone(),
                        object: new,
                    },
                );
            }
        },
    )
}

pub fn delete_in_effect(
    asset: &mut EffectAsset,
    system: usize,
    index: usize,
) -> Result<(), String> {
    edit_in_effect(
        asset,
        system,
        index,
        |sim| delete(sim, index),
        |draft, old| draft.remove_emitter_target(&old),
    )
}

pub fn set_burst_mode_in_effect(
    asset: &mut EffectAsset,
    system: usize,
    index: usize,
    burst: bool,
) -> Result<(), String> {
    edit_in_effect(
        asset,
        system,
        index,
        |sim| set_burst_mode(sim, index, burst),
        |draft, old| {
            if burst {
                draft.remove_force_target(&old);
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::FireForce;

    #[test]
    fn fire_object_operations_remap_only_local_targets_and_reject_conflicts() {
        let mut sim = FireSimulationDefinition::default();
        let original = sim.objects[0].id.clone();
        let force = FireObject::new(
            LocalId::new("force").unwrap(),
            "风",
            FireObjectKind::Force(FireForce {
                targets: Some(vec![original.clone()]),
                ..Default::default()
            }),
        );
        let i = add(&mut sim, force).unwrap();
        let valid = sim.clone();
        assert!(duplicate(&mut sim, 0, original.clone()).is_err());
        assert_eq!(sim, valid);
        let next = LocalId::new("copy").unwrap();
        let copy = duplicate(&mut sim, 0, next.clone()).unwrap();
        let targets = |s: &FireSimulationDefinition| {
            let FireObjectKind::Force(f) = &s.objects[i].kind else {
                panic!("force")
            };
            f.targets.clone().unwrap()
        };
        assert_eq!(targets(&sim), vec![original.clone(), next]);
        set_burst_mode(&mut sim, 0, true).unwrap();
        assert_eq!(targets(&sim), vec![sim.objects[copy].id.clone()]);
        delete(&mut sim, copy).unwrap();
        assert!(targets(&sim).is_empty());
        sim.validate().unwrap();
    }
}
