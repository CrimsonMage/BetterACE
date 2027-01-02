//! Pinned native EmoteManager category selection and explicit-time execution.
mod checkpoint;
pub mod drop_stamp;
pub mod item_speech;
use bace_content::{Emote, EmoteAction};
use bace_gameplay_api::{
    NpcCompletion, NpcContext, NpcFailure, NpcOperation, NpcQuery, NpcQueryValue,
};
pub use checkpoint::{NativeCheckpoint, NativePendingRow, NativeScheduledRow};
use std::sync::Arc;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NpcActorFacts {
    pub player: bool,
    pub creature: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct NativeTrigger {
    pub category: u32,
    pub quest: Option<String>,
    pub vendor: Option<i32>,
    pub template: Option<u32>,
    pub style: Option<u32>,
    pub motion: Option<u32>,
    pub health_fraction: Option<f32>,
    pub random: bool,
}
impl Default for NativeTrigger {
    fn default() -> Self {
        Self {
            category: 0,
            quest: None,
            vendor: None,
            template: None,
            style: None,
            motion: None,
            health_fraction: None,
            random: true,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct NativeLimits {
    pub sets: usize,
    pub actions: usize,
    pub chains: usize,
    pub instructions: usize,
}
impl Default for NativeLimits {
    fn default() -> Self {
        Self {
            sets: 4096,
            actions: 65536,
            chains: 76,
            instructions: 65536,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeError {
    InvalidContent,
    Capacity,
    Budget,
    Time,
    Busy,
    UnknownTicket,
    Owner(NpcFailure),
}
impl From<NpcFailure> for NativeError {
    fn from(e: NpcFailure) -> Self {
        Self::Owner(e)
    }
}
#[derive(Clone, Debug)]
pub struct NativeProgram {
    pub(crate) sets: Vec<Emote>,
    limits: NativeLimits,
    generation_timer: Option<GenerationTimer>,
}
#[derive(Clone, Copy, Debug)]
enum GenerationTimer {
    PairedStop,
    DeferredChoice,
}
/// This port never grants success merely for emitting an effect. A mutable owner
/// applies a change or returns Pending until its real/durable completion arrives.
pub trait NativeEmoteHost {
    fn facts(&self, actor: bace_types::EntityId) -> Option<NpcActorFacts>;
    fn draw(&mut self) -> Result<f64, NpcFailure>;
    fn query(&mut self, context: NpcContext, query: NpcQuery) -> Result<NpcQueryValue, NpcFailure>;
    fn execute(
        &mut self,
        context: NpcContext,
        operation: NpcOperation,
    ) -> Result<NpcCompletion, NpcFailure>;
    fn text(
        &mut self,
        context: NpcContext,
        message: &str,
        quest: Option<&str>,
    ) -> Result<String, NpcFailure>;
}
pub(crate) fn name_eq(a: &str, b: &str) -> bool {
    fn folded(s: &str) -> impl Iterator<Item = char> + '_ {
        s.chars().map(|c| {
            // OrdinalIgnoreCase does not fold dotless i or long s into ASCII.
            if matches!(c, '\u{0131}' | '\u{017f}') {
                return c;
            }
            let mut uppercase = c.to_uppercase();
            let first = uppercase.next().unwrap_or(c);
            if uppercase.next().is_none() { first } else { c }
        })
    }
    folded(a).eq(folded(b))
}
impl NativeProgram {
    pub fn prepare(sets: Vec<Emote>, limits: NativeLimits) -> Result<Self, NativeError> {
        // Patches v0.9.295 includes five-day event timers (WCIDs 72374 and
        // 29695). Keep a finite one-week bound for authored delays.
        const MAX_AUTHORED_DELAY_SECONDS: f32 = 604_800.0;
        if limits.sets == 0
            || limits.sets > 4096
            || limits.actions == 0
            || limits.actions > 65536
            || limits.chains == 0
            || limits.chains > 76
            || limits.instructions == 0
            || limits.instructions > 65536
            || sets.len() > limits.sets
        {
            return Err(NativeError::Capacity);
        }
        let mut count = 0usize;
        for set in &sets {
            count = count
                .checked_add(set.actions.len())
                .ok_or(NativeError::Capacity)?;
            if count > limits.actions {
                return Err(NativeError::Capacity);
            }
            if !(0..=38).contains(&set.category)
                || !set.probability.is_finite()
                // ACE GetEmoteSet orders thresholds greater than the draw.
                // Preserve above-one values such as WCIDs 31290, 48821 and 48822.
                || set.probability < 0.0
                || set.quest.as_ref().is_some_and(|q| q.len() > 4096)
            {
                return Err(NativeError::InvalidContent);
            }
            for a in &set.actions {
                if !crate::native_actions::known(a.r#type)
                    || !a.delay.is_finite()
                    || a.delay < 0.0
                    || a.delay > MAX_AUTHORED_DELAY_SECONDS
                    || !a.extent.is_finite()
                    || [&a.message, &a.test_string]
                        .iter()
                        .any(|s| s.as_ref().is_some_and(|s| s.len() > 65536))
                {
                    return Err(NativeError::InvalidContent);
                }
            }
        }
        let generation_timer = Self::generation_timer(&sets);
        Ok(Self {
            sets,
            limits,
            generation_timer,
        })
    }
    pub fn select(
        &self,
        trigger: &NativeTrigger,
        draw: Option<f64>,
    ) -> Result<Option<usize>, NativeError> {
        Self::select_set(&self.sets, trigger, draw)
    }

    /// ACE EmoteManager.ForceMotion targets the wielder. Only complete,
    /// immediate singleton sets with a supported stationary motion qualify.
    pub fn equipment_motion(
        source: &bace_content::WeenieV1,
        trigger: drop_stamp::ItemTrigger,
    ) -> Option<u32> {
        use drop_stamp::ItemTrigger::{Unwield, Wield};
        if !matches!(trigger, Wield | Unwield) {
            return None;
        }
        let mut sets = source
            .properties
            .emotes
            .iter()
            .filter(|s| s.category == trigger as i32);
        let set = sets.next()?;
        if sets.next().is_some()
            || set.probability != 1.
            || set.quest.is_some()
            || set.vendor_type.is_some()
            || set.weenie_class_id.is_some()
            || set.style.is_some()
            || set.substyle.is_some()
            || set.min_health.is_some()
            || set.max_health.is_some()
        {
            return None;
        }
        let [action] = set.actions.as_slice() else {
            return None;
        };
        if action.r#type != 52 || action.delay != 0. || action.extent != 1. {
            return None;
        }
        let motion = action.motion?;
        matches!(motion, 0x4100_0013 | 0x4100_0003 | 0x1300_0090).then_some(motion)
    }

    /// A committed item or door transition may project only self-contained
    /// broadcast sets. Never execute the visible prefix of a quest script.
    pub fn immediate_broadcasts(
        source: &bace_content::WeenieV1,
        category: u32,
        draw: f64,
    ) -> &[EmoteAction] {
        let kind = match category {
            7 if source.weenie_type == 19 => {
                let ints = &source.properties.ints;
                if ints
                    .iter()
                    .any(|p| (p.id == 83 && p.value & 2 == 0) || (p.id == 119 && p.value == 0))
                {
                    return &[];
                }
                17 // LocalBroadcast
            }
            10 | 25 | 26 => 18, // DirectBroadcast
            _ => return &[],
        };
        let sets = &source.properties.emotes;
        let trigger = NativeTrigger {
            category,
            ..Default::default()
        };
        let Ok(Some(index)) = Self::select_set(sets, &trigger, Some(draw)) else {
            return &[];
        };
        let set = &sets[index];
        if set.quest.is_some()
            || set.actions.len() > 8
            || set.actions.iter().any(|a| {
                a.r#type != kind
                    || a.delay != 0.0
                    || a.message
                        .as_ref()
                        .is_none_or(|s| s.is_empty() || s.len() > 1024 || s.contains('%'))
            })
        {
            return &[];
        }
        &set.actions
    }

    fn select_set(
        sets: &[Emote],
        trigger: &NativeTrigger,
        draw: Option<f64>,
    ) -> Result<Option<usize>, NativeError> {
        if trigger.category > 38 {
            return Err(NativeError::InvalidContent);
        }
        if trigger.random && draw.is_none_or(|r| !r.is_finite() || !(0.0..1.0).contains(&r)) {
            return Err(NativeError::InvalidContent);
        }
        let mut result = None;
        for (index, set) in sets.iter().enumerate() {
            if set.category as u32 != trigger.category {
                continue;
            }
            if let Some(quest) = &trigger.quest {
                let matched = match &set.quest {
                    Some(q) => name_eq(q, quest),
                    None => matches!(trigger.category, 24 | 38),
                };
                if !matched {
                    continue;
                }
            }
            if trigger.vendor.is_some() && set.vendor_type != trigger.vendor {
                continue;
            }
            if trigger.template.is_some() && set.weenie_class_id != trigger.template {
                continue;
            }
            if trigger.category == 5
                && (set.style.is_some() && set.style != trigger.style
                    || set.substyle.is_some() && set.substyle != trigger.motion)
            {
                continue;
            }
            if trigger.category == 15
                && let Some(health) = trigger.health_fraction
                && (!health.is_finite()
                    || set.min_health.is_none_or(|v| health < v)
                    || set.max_health.is_none_or(|v| health > v))
            {
                continue;
            }
            if trigger.random {
                if f64::from(set.probability) <= draw.expect("validated draw") {
                    continue;
                }
                if result.is_none_or(|old: usize| set.probability < sets[old].probability) {
                    result = Some(index);
                }
            } else {
                return Ok(Some(index));
            }
        }
        Ok(result)
    }
    // Classify once at preparation. An extra service or reward on any path
    // must stay under the normal durable owner, even after a long delay.
    fn generation_timer(sets: &[Emote]) -> Option<GenerationTimer> {
        let mut generations = sets.iter().filter(|s| s.category == 9);
        let generation = generations.next()?;
        if generations.next().is_some()
            || !sets.iter().any(|s| s.category == 32)
            || !sets.iter().all(|s| matches!(s.category, 9 | 32))
        {
            return None;
        }
        let (jump, prefix) = generation.actions.split_last()?;
        let branch = jump.message.as_deref().filter(|s| !s.is_empty())?;
        if jump.r#type != 67 {
            return None;
        }
        let timer = match prefix {
            [] if jump.delay == 0. => GenerationTimer::PairedStop,
            [motion, stops @ ..]
                if motion.r#type == 5
                    && !stops.is_empty()
                    && stops
                        .iter()
                        .all(|stop| stop.r#type == 24 && stop.delay == 0.)
                    && jump.delay > 0. =>
            {
                GenerationTimer::DeferredChoice
            }
            _ => return None,
        };
        for set in sets.iter().filter(|s| s.category == 32) {
            if set.quest.as_deref() != Some(branch) {
                return None;
            }
            let start = match (timer, set.actions.as_slice()) {
                (GenerationTimer::PairedStop, [start, stop, again])
                    if stop.r#type == 24
                        && stop.delay > 0.
                        && stop.message == start.message
                        && again.r#type == 67
                        && again.delay == 0.
                        && again.message.as_deref() == Some(branch) =>
                {
                    start
                }
                (GenerationTimer::DeferredChoice, [broadcast, start, delete])
                    if broadcast.r#type == 16
                        && broadcast.delay == 0.
                        && delete.r#type == 77
                        && delete.delay == 0. =>
                {
                    start
                }
                _ => return None,
            };
            if start.r#type != 23
                || start.delay != 0.
                || start.message.as_deref().is_none_or(str::is_empty)
            {
                return None;
            }
        }
        Some(timer)
    }

    pub fn set_count(&self) -> usize {
        self.sets.len()
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NativeStep {
    Idle,
    Waiting,
    Executed { action: u32 },
    SourceNoop { action: u32 },
    Pending { ticket: u64 },
    Completed,
}
struct Work {
    inline: bool,
    depth: u16,
    set: usize,
    action: usize,
    due: f64,
    order: u64,
    context: NpcContext,
}
struct Pending {
    ticket: u64,
    work: Work,
}
pub struct NativeEmoteManager {
    program: Arc<NativeProgram>,
    work: Vec<Work>,
    pending: Vec<Pending>,
    detached: Vec<u64>,
    order: u64,
    remaining: usize,
}
impl NativeEmoteManager {
    pub fn new(program: Arc<NativeProgram>) -> Self {
        let capacity = program.limits.chains;
        Self {
            remaining: program.limits.instructions,
            program,
            work: Vec::with_capacity(capacity),
            pending: Vec::with_capacity(capacity),
            detached: Vec::with_capacity(capacity),
            order: 0,
        }
    }
    /// Stop only a targetless Generation timer after the owner approves
    /// retirement and ends any active event. A delayed Goto after StopEvent
    /// has no event to release and no selected continuation yet.
    /// ACE 47edade3 WorldObjects/Managers/EmoteManager.cs:396–401,1287–1295,1933.
    pub fn finish_generation_timer(
        &mut self,
        context: NpcContext,
        release: impl FnOnce(Option<&str>) -> bool,
    ) {
        let [row] = self.work.as_slice() else {
            return;
        };
        if context.target.is_some()
            || context != row.context
            || !self.pending.is_empty()
            || !self.detached.is_empty()
        {
            return;
        }
        let set = &self.program.sets[row.set];
        let active = match (self.program.generation_timer, set.category) {
            (Some(GenerationTimer::PairedStop), 32) if row.action == 1 => {
                set.actions[1].message.as_deref()
            }
            (Some(GenerationTimer::DeferredChoice), 9) if row.action + 1 == set.actions.len() => {
                None
            }
            _ => return,
        };
        if release(active) {
            self.cancel();
        }
    }

    pub fn busy(&self) -> bool {
        !self.work.is_empty() || !self.pending.is_empty()
    }
    pub fn has_category(&self, category: u32) -> bool {
        self.program
            .sets
            .iter()
            .any(|set| set.category as u32 == category)
    }
    pub fn trigger(
        &mut self,
        trigger: &NativeTrigger,
        context: NpcContext,
        now: f64,
        host: &mut impl NativeEmoteHost,
    ) -> Result<bool, NativeError> {
        if self.busy() {
            return Err(NativeError::Busy);
        }
        // ACE EmoteManager.DoVendorEmote selects both sets independently,
        // even if the requested subtype misses. Both use the same actor,
        // audience and clock. Category 5 (ordinary HeartBeat) is unrelated.
        if trigger.category == 2 && matches!(trigger.vendor, Some(1..=4)) {
            let heartbeat = NativeTrigger {
                category: 2,
                vendor: Some(5),
                ..Default::default()
            };
            let mut selected = [None; 2];
            for (slot, query) in selected.iter_mut().zip([trigger, &heartbeat]) {
                let draw = if query.random {
                    Some(host.draw()?)
                } else {
                    None
                };
                *slot = self
                    .program
                    .select(query, draw)?
                    .filter(|&index| !self.program.sets[index].actions.is_empty());
            }
            let count = selected.iter().flatten().count();
            let actions: usize = selected
                .iter()
                .flatten()
                .map(|&set| self.program.sets[set].actions.len())
                .sum();
            if count > self.program.limits.chains || actions > self.program.limits.instructions {
                return Err(NativeError::Capacity);
            }
            self.order
                .checked_add(count as u64)
                .ok_or(NativeError::Budget)?;
            if !now.is_finite()
                || now < 0.
                || selected.iter().flatten().any(|&set| {
                    !(now + f64::from(self.program.sets[set].actions[0].delay)).is_finite()
                })
            {
                return Err(NativeError::Time);
            }
            self.remaining = self.program.limits.instructions;
            for set in selected.into_iter().flatten() {
                // Equal scheduling depth keeps the subtype first on a tie.
                self.schedule(set, 0, context, now, 0, true)?;
            }
            return Ok(count > 0);
        }
        self.remaining = self.program.limits.instructions;
        self.enqueue_trigger(trigger, context, now, 0, host)
    }
    fn enqueue_trigger(
        &mut self,
        trigger: &NativeTrigger,
        context: NpcContext,
        now: f64,
        depth: u16,
        host: &mut impl NativeEmoteHost,
    ) -> Result<bool, NativeError> {
        if self.work.len() + self.pending.len() >= self.program.limits.chains {
            return Err(NativeError::Capacity);
        }
        let draw = if trigger.random {
            Some(host.draw()?)
        } else {
            None
        };
        let Some(set) = self.program.select(trigger, draw)? else {
            return Ok(false);
        };
        if self.program.sets[set].actions.is_empty() {
            return Ok(false);
        }
        self.schedule(set, 0, context, now, depth, true)?;
        Ok(true)
    }
    fn schedule(
        &mut self,
        set: usize,
        action: usize,
        context: NpcContext,
        now: f64,
        depth: u16,
        inline_allowed: bool,
    ) -> Result<(), NativeError> {
        if depth as usize >= self.program.limits.chains {
            return Err(NativeError::Capacity);
        }
        if self.work.len() + self.pending.len() >= self.program.limits.chains {
            return Err(NativeError::Capacity);
        }
        let due = now + f64::from(self.program.sets[set].actions[action].delay);
        if !now.is_finite() || now < 0.0 || !due.is_finite() {
            return Err(NativeError::Time);
        }
        let order = self.order.checked_add(1).ok_or(NativeError::Budget)?;
        self.order = order;
        self.work.push(Work {
            inline: inline_allowed && due == now,
            depth,
            set,
            action,
            due,
            order,
            context,
        });
        Ok(())
    }
    pub fn step(
        &mut self,
        now: f64,
        host: &mut impl NativeEmoteHost,
    ) -> Result<NativeStep, NativeError> {
        if !now.is_finite() || now < 0.0 {
            return Err(NativeError::Time);
        }
        let Some(index) = self
            .work
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                b.inline.cmp(&a.inline).then_with(|| {
                    if a.inline && b.inline {
                        b.depth.cmp(&a.depth).then(a.order.cmp(&b.order))
                    } else {
                        a.due.total_cmp(&b.due).then(a.order.cmp(&b.order))
                    }
                })
            })
            .map(|(i, _)| i)
        else {
            return Ok(if self.pending.is_empty() {
                NativeStep::Idle
            } else {
                NativeStep::Waiting
            });
        };
        if self.work[index].due > now {
            return Ok(NativeStep::Waiting);
        }
        if self.remaining == 0 {
            return Err(NativeError::Budget);
        }
        if self.work[index].action == self.program.sets[self.work[index].set].actions.len() {
            self.work.swap_remove(index);
            return Ok(NativeStep::Completed);
        }
        if self.work.len() + self.pending.len() >= self.program.limits.chains
            && self.work[index].action + 1 < self.program.sets[self.work[index].set].actions.len()
            && crate::native_actions::branches(
                self.program.sets[self.work[index].set].actions[self.work[index].action].r#type,
            )
        {
            return Err(NativeError::Capacity);
        }
        let work = self.work.swap_remove(index);
        let set = &self.program.sets[work.set];
        let action = &set.actions[work.action];
        let code = action.r#type;
        let outcome =
            crate::native_actions::execute(&self.program, set, action, work.context, host);
        let (completion, source_noop) = match outcome {
            Ok(v) => v,
            Err(NativeError::Owner(NpcFailure::Capacity | NpcFailure::DurabilityPending)) => {
                self.work.push(work);
                return Ok(NativeStep::Waiting);
            }
            Err(e) => {
                self.work.push(work);
                return Err(e);
            }
        };
        self.remaining -= 1;
        if let NpcCompletion::Detached { ticket, post_delay } = completion {
            if ticket == 0
                || self.detached.len() >= self.program.limits.chains
                || self.detached.contains(&ticket)
                || !post_delay.is_finite()
                || post_delay < 0.0
            {
                self.work.push(work);
                return Err(NativeError::Capacity);
            }
            self.detached.push(ticket);
            self.finish(work, NpcCompletion::Applied { post_delay }, now, host)?;
            return Ok(NativeStep::Pending { ticket });
        }
        if let NpcCompletion::Pending { ticket } = completion {
            if self.pending.iter().any(|p| p.ticket == ticket) {
                self.work.push(work);
                return Err(NativeError::UnknownTicket);
            }
            self.pending.push(Pending { ticket, work });
            return Ok(NativeStep::Pending { ticket });
        }
        self.finish(work, completion, now, host)?;
        Ok(if source_noop {
            NativeStep::SourceNoop { action: code }
        } else {
            NativeStep::Executed { action: code }
        })
    }
    fn finish(
        &mut self,
        work: Work,
        completion: NpcCompletion,
        now: f64,
        host: &mut impl NativeEmoteHost,
    ) -> Result<(), NativeError> {
        let action = &self.program.sets[work.set].actions[work.action];
        if let NpcCompletion::Branch { category } = completion {
            let trigger = NativeTrigger {
                category,
                quest: action.message.clone(),
                random: true,
                ..Default::default()
            };
            self.enqueue_trigger(
                &trigger,
                work.context,
                now,
                work.depth.checked_add(1).ok_or(NativeError::Budget)?,
                host,
            )?;
        }
        let delay = match completion {
            NpcCompletion::Applied { post_delay } => post_delay,
            _ => 0.0,
        };
        if !delay.is_finite() || delay < 0.0 {
            return Err(NativeError::Time);
        }
        if work.action + 1 < self.program.sets[work.set].actions.len() {
            self.schedule(
                work.set,
                work.action + 1,
                work.context,
                now + delay,
                work.depth,
                delay == 0.0,
            )?;
        } else if delay > 0.0 {
            let due = now + delay;
            if !due.is_finite() {
                return Err(NativeError::Time);
            }
            self.order = self.order.checked_add(1).ok_or(NativeError::Budget)?;
            self.work.push(Work {
                inline: false,
                depth: work.depth,
                set: work.set,
                action: work.action + 1,
                context: work.context,
                due,
                order: self.order,
            });
        }
        Ok(())
    }
    pub fn complete(
        &mut self,
        ticket: u64,
        completion: NpcCompletion,
        now: f64,
        host: &mut impl NativeEmoteHost,
    ) -> Result<(), NativeError> {
        if matches!(
            completion,
            NpcCompletion::Pending { .. } | NpcCompletion::Detached { .. }
        ) {
            return Err(NativeError::UnknownTicket);
        }
        if !now.is_finite()
            || now < 0.0
            || matches!(completion,NpcCompletion::Applied{post_delay} if !post_delay.is_finite()||post_delay<0.0)
        {
            return Err(NativeError::Time);
        }
        if self.work.len() + self.pending.len() >= self.program.limits.chains
            && matches!(completion, NpcCompletion::Branch { .. })
        {
            return Err(NativeError::Capacity);
        }
        let index = self
            .pending
            .iter()
            .position(|p| p.ticket == ticket)
            .ok_or(NativeError::UnknownTicket)?;
        let pending = self.pending.swap_remove(index);
        self.finish(pending.work, completion, now, host)
    }
    pub fn program(&self) -> &Arc<NativeProgram> {
        &self.program
    }
    pub fn detach_pending(
        &mut self,
        ticket: u64,
        post_delay: f64,
        now: f64,
        host: &mut impl NativeEmoteHost,
    ) -> Result<(), NativeError> {
        if !now.is_finite()
            || now < 0.0
            || !post_delay.is_finite()
            || post_delay < 0.0
            || self.detached.len() >= self.program.limits.chains
            || self.detached.contains(&ticket)
        {
            return Err(NativeError::Capacity);
        }
        let index = self
            .pending
            .iter()
            .position(|p| p.ticket == ticket)
            .ok_or(NativeError::UnknownTicket)?;
        let pending = self.pending.swap_remove(index);
        self.detached.push(ticket);
        self.finish(
            pending.work,
            NpcCompletion::Applied { post_delay },
            now,
            host,
        )
    }
    pub fn has_detached(&self) -> bool {
        !self.detached.is_empty()
    }
    pub fn complete_detached(&mut self, ticket: u64) -> Result<(), NativeError> {
        let index = self
            .detached
            .iter()
            .position(|v| *v == ticket)
            .ok_or(NativeError::UnknownTicket)?;
        self.detached.swap_remove(index);
        Ok(())
    }
    pub fn cancel(&mut self) {
        self.work.clear();
        self.pending.clear();
    }
}
pub(crate) fn text(a: &EmoteAction) -> String {
    a.message.clone().unwrap_or_default()
}
