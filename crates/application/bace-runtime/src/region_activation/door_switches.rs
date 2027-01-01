//! Cold link preparation for authored switches and buttons that drive doors.
use super::*;
use bace_simulation::{MAX_DOOR_SWITCH_CHAIN, PreparedDoorSwitch, PreparedSwitchAnimation};
use bace_types::{CellId, EntityId};

pub(super) fn authored_links(
    region: &crate::world_content::PreparedRegion,
) -> BTreeMap<EntityId, EntityId> {
    let instances = &region.instances;
    let source = |id| {
        instances
            .binary_search_by_key(&id, |row| row.source.guid)
            .ok()
            .map(|i| &instances[i])
    };
    let mut parents = BTreeMap::new();
    for parent in instances {
        for child in &parent.links {
            if source(child.child_guid).is_some_and(|row| row.template.weenie_type == 26) {
                parents
                    .entry(child.child_guid)
                    .and_modify(|value| *value = None)
                    .or_insert(Some(parent.source.guid));
            }
        }
    }

    // GDLE CWeenieObject::EnsureLink installs the linked child's activation
    // target as its non-generator parent, overriding the template IID.
    let target = |id| {
        let row = source(id)?;
        match parents.get(&id) {
            Some(parent) => *parent,
            None if !row.source.is_link_child => row
                .template
                .properties
                .instance_ids
                .iter()
                .find(|p| p.id == 16 && p.value != 0)
                .map(|p| p.value),
            None => None,
        }
    };

    instances
        .iter()
        .filter(|row| row.template.weenie_type == 26)
        .filter_map(|row| {
            let id = row.source.guid;
            let first = target(id)?;
            let mut next = first;
            for _ in 0..MAX_DOOR_SWITCH_CHAIN {
                let candidate = source(next)?;
                if !candidate.template.properties.generators.is_empty() {
                    return None;
                }
                match candidate.template.weenie_type {
                    19 if !candidate.source.is_link_child => {
                        return Some((EntityId(id), EntityId(first)));
                    }
                    26 => next = target(next)?,
                    _ => return None,
                }
            }
            None
        })
        .collect()
}

impl VerifiedRegionAssets {
    pub(crate) fn prepare_door_switches(
        &mut self,
        region: &PreparedRegionActivation,
        roots: &bace_simulation::PreparedGeneratorRegion,
    ) -> Result<Vec<PreparedDoorSwitch>, String> {
        let mut switches = Vec::with_capacity(region.door_switches.len());
        let mut budget = 16 * 1024 * 1024;
        for instance in &region.content.instances {
            let entity = EntityId(instance.source.guid);
            let Some(&target) = region.door_switches.get(&entity) else {
                continue;
            };
            let root = roots
                .roots
                .iter()
                .find(|root| root.entity == entity)
                .ok_or_else(|| format!("door switch {:#010x} has no admitted root", entity.0))?;
            let template = &instance.template;
            let float = |id| {
                template
                    .properties
                    .floats
                    .iter()
                    .find(|p| p.id == id)
                    .map_or(0.0, |p| p.value)
            };
            let use_radius = float(54) as f32;
            if !use_radius.is_finite() || !(0.0..=192.0).contains(&use_radius) {
                return Err("authored switch use radius invalid".into());
            }
            let reset = float(11);
            if !reset.is_finite() {
                return Err("authored switch reset interval invalid".into());
            }
            let reset_ticks = super::doors::seconds_to_ticks(reset.max(0.0), true)?;
            let animation = self.prepare_switch_animation(template, &mut budget)?;
            switches.push(PreparedDoorSwitch {
                entity,
                target,
                cell: CellId(root.location.cell),
                use_radius,
                reset_ticks,
                animation,
            });
        }
        Ok(switches)
    }

    fn prepare_switch_animation(
        &mut self,
        template: &bace_content::WeenieV1,
        budget: &mut usize,
    ) -> Result<Option<PreparedSwitchAnimation>, String> {
        let data_id = |id| {
            template
                .properties
                .data_ids
                .iter()
                .find(|p| p.id == id && p.value != 0)
                .map(|p| p.value)
        };
        let Some(command) = data_id(24) else {
            // GDLE PlaySwitchMotion leaves the switch stationary when this
            // quality is absent. ACE's fallback Twitch1 is not used here.
            return Ok(None);
        };
        let table = self.cached_motion(data_id(2).ok_or("switch motion table absent")?, budget)?;
        let Some(&forward) = table.style_defaults.get(&table.default_style) else {
            return Ok(None);
        };
        let mut error = None;
        let seconds = super::recalls::source_animation_length(&table, command, |id| {
            match self.cached_animation(id, budget) {
                Ok(animation) => Some(animation.num_frames as usize),
                Err(reason) => {
                    error = Some(reason);
                    None
                }
            }
        });
        let seconds = seconds.map_err(|reason| error.unwrap_or(reason))?;
        if seconds == 0.0 {
            // GDLE still activates the target if PerformMovement finds no
            // action link. There is no synthetic switch animation.
            return Ok(None);
        }
        Ok(Some(PreparedSwitchAnimation {
            style: table.default_style as u16,
            forward: forward as u16,
            command: command as u16,
            duration_ticks: super::doors::seconds_to_ticks(f64::from(seconds), false)?,
        }))
    }
}
