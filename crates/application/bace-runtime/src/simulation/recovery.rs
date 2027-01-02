//! Complete simulation ownership recovery and unresolved-output gate.
use super::*;

/// Recovery transfers the single kernel owner; it never acknowledges persistence.
#[must_use = "retain the kernel and unresolved commands until lifecycle/save drain completes"]
pub struct SimulationExit {
    pub social: RecoveredSocial,
    pub player_deaths: RecoveredPlayerDeaths,
    pub interactions: RecoveredInteractions,
    pub regions: RecoveredRegions,
    pub pve_services: RecoveredPveServices,
    pub npc_services: RecoveredNpcServices,
    pub inventory_output: RecoveredInventory,
    pub visibility: RecoveredVisibility,
    pub object_view: RecoveredObjectView,
    pub locomotion: RecoveredLocomotion,
    pub physical_resource: RecoveredPhysicalResource,
    pub magic_resource: RecoveredMagicResource,
    pub player_snapshots: RecoveredPlayerSnapshots,
    pub item_mana_queries: RecoveredItemManaQueries,
    pub player_admissions: RecoveredPlayerAdmissions,
    pub region_admissions: RecoveredRegionAdmissions,
    pub report: SimulationReport,
    pub kernel: Kernel,
    pub unprocessed_commands: Vec<Command>,
    pub undelivered_outcomes: Vec<ProgressionOutcome>,
    pub undelivered_combat_outcomes: Vec<CombatOutcome>,
    pub undelivered_combat_events: Vec<CombatEvent>,
    pub undelivered_death_proposals: Vec<DeathProposal>,
    pub undelivered_pve_events: Vec<PveEvent>,
    pub undelivered_door_outcomes: Vec<DoorOutcome>,
    pub undelivered_door_events: Vec<DoorEvent>,
    pub undelivered_npc_proposals: Vec<NpcProposal>,
    pub undelivered_npc_notifications: Vec<NpcNotification>,
    pub undelivered_cast_outcomes: Vec<CastOutcome>,
    pub undelivered_magic_events: Vec<MagicEvent>,
    pub undelivered_inventory_proposals: Vec<InventoryTicket>,
    pub undelivered_physical_launches: Vec<PhysicalLaunchProposal>,
    pub undelivered_physical_events: Vec<PhysicalCombatEvent>,
    pub undelivered_server_cast_outcomes: Vec<ServerCastOutcome>,
    pub undelivered_skill_outcomes: Vec<SkillOutcome>,
    pub undelivered_skill_device_outcomes: Vec<SkillDeviceOutcome>,
    pub undelivered_skill_device_proposals: Vec<SkillDeviceTicket>,
    pub undelivered_attribute_transfer_outcomes: Vec<AttributeTransferOutcome>,
    pub undelivered_healing_kit_outcomes: Vec<bace_simulation::HealingKitOutcome>,
    pub undelivered_mana_stone_outcomes: Vec<bace_simulation::ManaStoneOutcome>,
    pub undelivered_attribute_transfer_proposals: Vec<AttributeTransferDeviceTicket>,
    pub undelivered_crafting_proposals: Vec<CraftingTicket>,
    pub undelivered_crafting_outcomes: Vec<CraftingOutcome>,
    pub undelivered_ui_outcomes: Vec<UiOutcome>,
    pub undelivered_pet_events: Vec<PetEvent>,
    pub undelivered_pet_outcomes: Vec<bace_simulation::PetOutcome>,
    pub undelivered_vendor_outcomes: Vec<bace_simulation::VendorOutcome>,
    pub undelivered_housing_outcomes: Vec<bace_simulation::HousingCommandOutcome>,
    pub undelivered_portal_proposals: Vec<PortalServiceTicket>,
    pub undelivered_portal_events: Vec<PortalServiceEvent>,
    pub undelivered_generator_requests: Vec<GeneratorHostRequest>,
    pub undelivered_generator_events: Vec<GeneratorWorldEvent>,
    pub undelivered_generator_outcomes: Vec<GeneratorCommandOutcome>,
    pub undelivered_generator_retirements: Vec<GeneratedRetirementTicket>,
    pub undelivered_housing_proposals: Vec<HousingTicket>,
    pub failure: Option<SimulationError>,
}
impl SimulationExit {
    /// Terminal-only proof after every adapter/save owner has already drained.
    /// Failure leaves this entire recovered kernel and every output available.
    pub fn prepare_durable_shutdown(&mut self) -> Result<(), String> {
        if self.failure.is_some() || !self.unprocessed_commands.is_empty() {
            return Err("simulation failure or unprocessed commands retained".into());
        }
        self.kernel
            .discard_idle_preparation()
            .map_err(str::to_owned)?;
        let blockers: Vec<_> = self
            .kernel
            .world()
            .has_live_state()
            .then_some("live world")
            .into_iter()
            .chain(self.recovery_blockers())
            .take(8)
            .collect();
        if !blockers.is_empty() {
            let region_detail = if self.regions.has_state() {
                format!(
                    "; region notices {} (first: {:?}), unload tickets {}",
                    self.regions.events.len(),
                    self.regions.events.first(),
                    self.regions.unloads.len()
                )
            } else {
                String::new()
            };
            return Err(format!(
                "simulation shutdown has unresolved owners ({}){region_detail}",
                blockers.join(", "),
            ));
        }
        Ok(())
    }
    pub(super) fn requires_recovery(&self) -> bool {
        self.recovery_blockers().next().is_some()
    }

    fn recovery_blockers(&self) -> impl Iterator<Item = &'static str> {
        [
            (
                "recovered region admissions",
                self.region_admissions.has_state(),
            ),
            (
                "kernel region admission",
                self.kernel.has_region_admission_work(),
            ),
            (
                "recovered player admissions",
                self.player_admissions.has_state(),
            ),
            (
                "kernel player admission",
                self.kernel.has_player_admission_work(),
            ),
            (
                "recovered player snapshots",
                self.player_snapshots.has_state(),
            ),
            (
                "kernel player snapshot",
                self.kernel.has_player_snapshot_work(),
            ),
            (
                "recovered item mana queries",
                self.item_mana_queries.has_state(),
            ),
            (
                "kernel item mana query",
                self.kernel.has_item_mana_query_work(),
            ),
            ("recovered pve services", self.pve_services.has_state()),
            ("recovered npc services", self.npc_services.has_state()),
            (
                "recovered inventory output",
                self.inventory_output.has_state(),
            ),
            (
                "kernel inventory command",
                self.kernel.has_inventory_command_state(),
            ),
            ("recovered visibility", self.visibility.has_state()),
            ("recovered object view", self.object_view.has_state()),
            ("recovered locomotion", self.locomotion.has_state()),
            (
                "recovered physical resource",
                self.physical_resource.has_state(),
            ),
            ("recovered magic resource", self.magic_resource.has_state()),
            ("kernel visibility", self.kernel.has_visibility_work()),
            ("kernel object view", self.kernel.has_object_view_work()),
            ("kernel locomotion", self.kernel.has_locomotion_work()),
            (
                "kernel physical resource",
                self.kernel.has_physical_resource_work(),
            ),
            (
                "kernel magic resource",
                self.kernel.has_magic_resource_work(),
            ),
            ("kernel npc service", self.kernel.has_npc_service_work()),
            ("recovered region output", self.regions.has_state()),
            (
                "kernel region unload",
                self.kernel.has_region_unload_state(),
            ),
            ("kernel staff", self.kernel.has_staff_state()),
            ("recovered interactions", self.interactions.has_state()),
            ("kernel recall", self.kernel.has_recall_state()),
            ("recovered player deaths", self.player_deaths.has_state()),
            ("kernel player death", self.kernel.has_player_death_state()),
            (
                "kernel corpse expiry",
                self.kernel.has_corpse_expiry_state(),
            ),
            ("recovered social", self.social.has_state()),
            ("kernel social", self.kernel.has_social_state()),
            ("kernel characters", self.kernel.has_characters()),
            ("kernel magic", self.kernel.has_magic_state()),
            ("world motion", self.kernel.world().has_motion_state()),
            (
                "world vital reservations",
                self.kernel.world().has_vital_reservations(),
            ),
            ("kernel pet", self.kernel.has_pet_state()),
            ("kernel pet command", self.kernel.has_pet_command_state()),
            ("kernel portal", self.kernel.has_portal_state()),
            (
                "kernel physical combat",
                self.kernel.has_physical_combat_state(),
            ),
            ("kernel inventory", self.kernel.has_inventory_state()),
            (
                "kernel character feature",
                self.kernel.has_character_feature_work(),
            ),
            ("kernel crafting", self.kernel.has_crafting_state()),
            ("kernel generator", self.kernel.has_generator_state()),
            ("kernel housing", self.kernel.has_housing_state()),
            (
                "undelivered cast outcomes",
                !self.undelivered_cast_outcomes.is_empty(),
            ),
            (
                "undelivered magic events",
                !self.undelivered_magic_events.is_empty(),
            ),
            (
                "undelivered inventory proposals",
                !self.undelivered_inventory_proposals.is_empty(),
            ),
            (
                "undelivered physical launches",
                !self.undelivered_physical_launches.is_empty(),
            ),
            (
                "undelivered physical events",
                !self.undelivered_physical_events.is_empty(),
            ),
            (
                "undelivered server cast outcomes",
                !self.undelivered_server_cast_outcomes.is_empty(),
            ),
            (
                "undelivered skill outcomes",
                !self.undelivered_skill_outcomes.is_empty(),
            ),
            (
                "undelivered skill device outcomes",
                !self.undelivered_skill_device_outcomes.is_empty(),
            ),
            (
                "undelivered skill device proposals",
                !self.undelivered_skill_device_proposals.is_empty(),
            ),
            (
                "undelivered attribute transfer outcomes",
                !self.undelivered_attribute_transfer_outcomes.is_empty(),
            ),
            (
                "undelivered healing kit outcomes",
                !self.undelivered_healing_kit_outcomes.is_empty(),
            ),
            (
                "undelivered mana stone outcomes",
                !self.undelivered_mana_stone_outcomes.is_empty(),
            ),
            ("kernel healing kit", self.kernel.has_healing_kit_work()),
            (
                "undelivered attribute transfer proposals",
                !self.undelivered_attribute_transfer_proposals.is_empty(),
            ),
            (
                "undelivered crafting proposals",
                !self.undelivered_crafting_proposals.is_empty(),
            ),
            (
                "undelivered crafting outcomes",
                !self.undelivered_crafting_outcomes.is_empty(),
            ),
            (
                "undelivered ui outcomes",
                !self.undelivered_ui_outcomes.is_empty(),
            ),
            (
                "undelivered pet events",
                !self.undelivered_pet_events.is_empty(),
            ),
            (
                "undelivered pet outcomes",
                !self.undelivered_pet_outcomes.is_empty(),
            ),
            (
                "undelivered vendor outcomes",
                !self.undelivered_vendor_outcomes.is_empty(),
            ),
            (
                "undelivered housing outcomes",
                !self.undelivered_housing_outcomes.is_empty(),
            ),
            (
                "undelivered portal proposals",
                !self.undelivered_portal_proposals.is_empty(),
            ),
            (
                "undelivered portal events",
                !self.undelivered_portal_events.is_empty(),
            ),
            (
                "undelivered generator requests",
                !self.undelivered_generator_requests.is_empty(),
            ),
            (
                "undelivered generator events",
                !self.undelivered_generator_events.is_empty(),
            ),
            (
                "undelivered generator outcomes",
                !self.undelivered_generator_outcomes.is_empty(),
            ),
            (
                "undelivered generator retirements",
                !self.undelivered_generator_retirements.is_empty(),
            ),
            (
                "undelivered housing proposals",
                !self.undelivered_housing_proposals.is_empty(),
            ),
            ("kernel npc", self.kernel.has_npc_state()),
            (
                "undelivered npc proposals",
                !self.undelivered_npc_proposals.is_empty(),
            ),
            (
                "undelivered npc notifications",
                !self.undelivered_npc_notifications.is_empty(),
            ),
            (
                "kernel queued progression",
                self.kernel.has_queued_progression(),
            ),
            ("kernel queued combat", self.kernel.has_queued_combat()),
            ("kernel pve", self.kernel.has_pve_state()),
            ("kernel door", self.kernel.has_door_state()),
            ("kernel queued door", self.kernel.has_queued_door()),
            (
                "kernel pending door outcomes",
                self.kernel.pending_door_outcomes() != 0,
            ),
            (
                "kernel pending door events",
                self.kernel.pending_door_events() != 0,
            ),
            (
                "undelivered door outcomes",
                !self.undelivered_door_outcomes.is_empty(),
            ),
            (
                "undelivered door events",
                !self.undelivered_door_events.is_empty(),
            ),
            (
                "undelivered death proposals",
                !self.undelivered_death_proposals.is_empty(),
            ),
            (
                "undelivered pve events",
                !self.undelivered_pve_events.is_empty(),
            ),
            (
                "undelivered combat outcomes",
                !self.undelivered_combat_outcomes.is_empty(),
            ),
            (
                "undelivered combat events",
                !self.undelivered_combat_events.is_empty(),
            ),
            (
                "kernel pending combat outcomes",
                self.kernel.pending_combat_outcomes() != 0,
            ),
            (
                "kernel pending combat events",
                self.kernel.pending_combat_events() != 0,
            ),
            (
                "undelivered outcomes",
                !self.undelivered_outcomes.is_empty(),
            ),
            (
                "kernel pending progression outcomes",
                self.kernel.pending_progression_outcomes() != 0,
            ),
            (
                "queued gameplay commands",
                self.unprocessed_commands.iter().any(|command| {
                    matches!(
                        command,
                        Command::AdmitPlayer(_)
                            | Command::AdmitResidentRegion(_)
                            | Command::PlayerSnapshot(_)
                            | Command::ItemManaQuery(_)
                            | Command::PveService(_)
                            | Command::PlayerDeath(_)
                            | Command::PlayerDeathService(_)
                            | Command::Recall(_)
                            | Command::PortalResolution(_)
                            | Command::Chess(_)
                            | Command::Social { .. }
                            | Command::Fellowship { .. }
                            | Command::Allegiance { .. }
                            | Command::SocialControl(_)
                            | Command::Crafting(_)
                            | Command::Inventory(_)
                            | Command::SkillDevice(_)
                            | Command::Ui { .. }
                            | Command::TrainSkill { .. }
                            | Command::CommitSkill { .. }
                            | Command::RollbackSkill { .. }
                            | Command::RaiseProgression { .. }
                            | Command::Combat { .. }
                            | Command::UseDoor { .. }
                    )
                }),
            ),
        ]
        .into_iter()
        .filter_map(|(owner, retained)| retained.then_some(owner))
    }
}
impl std::fmt::Debug for SimulationExit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SimulationExit")
            .field("report", &self.report)
            .field("has_characters", &self.kernel.has_characters())
            .field("unprocessed_commands", &self.unprocessed_commands.len())
            .field("undelivered_outcomes", &self.undelivered_outcomes.len())
            .field(
                "undelivered_combat_outcomes",
                &self.undelivered_combat_outcomes.len(),
            )
            .field(
                "undelivered_combat_events",
                &self.undelivered_combat_events.len(),
            )
            .field(
                "undelivered_death_proposals",
                &self.undelivered_death_proposals.len(),
            )
            .field("undelivered_pve_events", &self.undelivered_pve_events.len())
            .field(
                "undelivered_door_outcomes",
                &self.undelivered_door_outcomes.len(),
            )
            .field(
                "undelivered_door_events",
                &self.undelivered_door_events.len(),
            )
            .field("failure", &self.failure)
            .finish()
    }
}
