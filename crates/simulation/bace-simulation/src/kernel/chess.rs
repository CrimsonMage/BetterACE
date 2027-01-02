//! Board and player lifetimes are owned by the simulation. Only the adapter
//! prepares appearance assets and allocates persistent-namespace object IDs.
use super::world_use::{WorldApproach, within_use_radius};
use super::*;
use bace_activities::chess::{
    ChessMatch, Color, Kind, LEASH_RADIUS, Outcome, Piece, RANGE_CHECK_SECONDS, Turn, USE_RADIUS,
};
use bace_gameplay_api::visibility::{AcceptedObjectView, ObjectViewRejection, VisibilityCandidate};
use std::collections::BTreeMap;
const SIDES: [Color; 2] = [Color::White, Color::Black];
const MAX_BOARDS: usize = 128;
const RANGE_TICKS: u64 = 30 * RANGE_CHECK_SECONDS as u64;

#[derive(Clone, Copy, Debug)]
pub enum ChessRequest {
    Join { board: EntityId, via_use: bool },
    Move { from: [i32; 2], to: [i32; 2] },
    Stalemate(bool),
    Quit,
    Pass,
}
#[derive(Debug)]
pub enum ChessCommand {
    Action(ActionContext, ChessRequest),
    Prepared {
        board: EntityId,
        token: u64,
        ai_delay: u16,
        ids: Option<[EntityId; 48]>,
    },
}
#[derive(Debug, Clone, Copy)]
pub enum ChessNotice {
    Join(i32, bool),
    Start,
    Move(i32),
    Opponent {
        color: i32,
        player: u32,
        from: [i32; 2],
        to: [i32; 2],
    },
    Stalemate(i32, bool),
    Over(i32, Option<[Option<i32>; 4]>),
}
#[derive(Debug, Clone)]
pub enum ChessEvent {
    Prepare {
        board: EntityId,
        token: u64,
        tick: u64,
    },
    Notify {
        board: EntityId,
        player: CharacterBinding,
        message: ChessNotice,
    },
    Retire {
        ids: Box<[EntityId; 48]>,
        tick: u64,
    },
}
struct Table {
    token: u64,
    game: ChessMatch,
    seats: [Option<(CharacterBinding, bool)>; 2],
    next_check: u64,
    ai_start: Option<u64>,
    ids: Option<[EntityId; 48]>,
}
struct Approach {
    player: CharacterBinding,
    board: EntityId,
    via_use: bool,
    walk: WorldApproach,
}
#[derive(Default)]
pub(super) struct Boards {
    tables: BTreeMap<EntityId, Table>,
    players: BTreeMap<EntityId, EntityId>,
    pieces: BTreeMap<EntityId, (EntityId, Piece)>,
    approaches: BTreeMap<EntityId, Approach>,
    events: VecDeque<ChessEvent>,
    next: u64,
}

fn slot(piece: Piece) -> usize {
    let i = piece.id as usize;
    if piece.kind == Kind::Queen && i % 16 >= 8 {
        32 + i / 16 * 8 + i % 8
    } else {
        i
    }
}
/// Every pawn has a separate replacement queen identity for promotion.
pub fn chess_templates() -> [u32; 48] {
    let mut out = [0; 48];
    for piece in bace_activities::chess::initial_pieces() {
        out[slot(piece)] = piece.wcid();
        if piece.kind == Kind::Pawn {
            let promoted = Piece {
                kind: Kind::Queen,
                ..piece
            };
            out[slot(promoted)] = promoted.wcid();
        }
    }
    out
}
impl Boards {
    fn refresh(&mut self, board: EntityId) {
        let table = &self.tables[&board];
        if let Some(ids) = table.ids {
            for id in ids {
                self.pieces.remove(&id);
            }
            for p in table.game.pieces() {
                self.pieces.insert(ids[slot(p)], (board, p));
            }
        }
    }
    pub(super) fn include_pieces(
        &self,
        candidates: &mut Vec<VisibilityCandidate>,
        limit: usize,
    ) -> bool {
        if self.pieces.is_empty() {
            return true;
        }
        let original = candidates.len();
        for index in 0..original {
            let candidate = candidates[index];
            let Some(table) = self.tables.get(&candidate.entity) else {
                continue;
            };
            let Some(ids) = table.ids else { continue };
            for piece in table.game.pieces() {
                if candidates.len() >= limit {
                    return false;
                }
                candidates.push(VisibilityCandidate {
                    entity: ids[slot(piece)],
                    distance_squared: candidate.distance_squared,
                });
            }
        }
        if candidates.len() != original {
            candidates.sort_unstable_by_key(|v| v.entity);
        }
        true
    }
    pub(super) fn view(
        &self,
        world: &World,
        id: EntityId,
    ) -> Option<Result<AcceptedObjectView, ObjectViewRejection>> {
        let (board, piece) = self.pieces.get(&id)?;
        Some(world.accepted_object_view(*board).map(|mut view| {
            view.entity = id;
            view.position[0] += piece.pos[0] as f32 - 3.5;
            view.position[1] += piece.pos[1] as f32 - 3.5;
            if piece.color == Color::Black {
                view.heading_radians += std::f32::consts::PI;
            }
            view.velocity = [0.0; 3];
            view.motion = Ok(None);
            view
        }))
    }
    fn notify(&mut self, board: EntityId, player: CharacterBinding, message: ChessNotice) {
        self.events.push_back(ChessEvent::Notify {
            board,
            player,
            message,
        });
    }
    fn start(&mut self, board: EntityId) {
        for (player, _) in self.tables[&board].seats.into_iter().flatten() {
            self.notify(board, player, ChessNotice::Start);
        }
    }
    fn moved(&mut self, board: EntityId, turn: Turn) {
        let side = turn.piece.color;
        let seats = self.tables[&board].seats;
        if let Some((player, _)) = seats[side as usize] {
            self.notify(board, player, ChessNotice::Move(turn.result));
        }
        if let Some((other, _)) = seats[side.opponent() as usize] {
            self.notify(
                board,
                other,
                ChessNotice::Opponent {
                    color: side as i32,
                    player: seats[side as usize].map_or(0, |s| s.0.actor.0),
                    from: turn.from,
                    to: turn.piece.pos,
                },
            );
        }
        self.refresh(board);
    }
}
impl Kernel {
    pub fn peek_chess_event(&self) -> Option<&ChessEvent> {
        self.chess.events.front()
    }
    pub fn take_chess_event(&mut self) -> Option<ChessEvent> {
        self.chess.events.pop_front()
    }
    pub(super) fn has_chess_work(&self) -> bool {
        !self.chess.events.is_empty()
            || !self.chess.tables.is_empty()
            || !self.chess.approaches.is_empty()
    }
    // One command can produce two turn notices, two results and one retirement.
    pub(super) fn chess_room(&self) -> bool {
        self.chess.events.len() + 5 <= self.outcome_capacity.max(8)
    }
    pub(super) fn handle_chess(&mut self, command: ChessCommand) {
        let (context, request) = match command {
            ChessCommand::Action(c, r) => (c, r),
            ChessCommand::Prepared {
                board,
                token,
                ai_delay,
                ids,
            } => {
                self.prepared_chess(board, token, ai_delay, ids);
                return;
            }
        };
        let player = CharacterBinding {
            actor: context.actor,
            account: context.account,
            session: context.session,
        };
        if self.characters.entered_binding(player.actor) != Some(player)
            || self
                .characters
                .authorize(context, self.world.body(player.actor).is_ok())
                .is_err()
        {
            return;
        }
        if let ChessRequest::Join { board, via_use } = request {
            if self.chess.players.contains_key(&player.actor)
                || self.chess.approaches.contains_key(&player.actor)
                || self.chess.approaches.len() >= MAX_BOARDS
                || !self.chess_reachable(player, board, 96.0)
            {
                self.chess
                    .notify(board, player, ChessNotice::Join(-1, via_use));
                return;
            }
            self.chess.approaches.insert(
                player.actor,
                Approach {
                    player,
                    board,
                    via_use,
                    walk: WorldApproach::new(self.tick),
                },
            );
            self.approach_chess(player.actor);
            return;
        }
        if matches!(request, ChessRequest::Quit) {
            self.leave_chess(player);
            return;
        }
        let Some(&board) = self.chess.players.get(&player.actor) else {
            return;
        };
        if !self.chess_reachable(player, board, LEASH_RADIUS) {
            self.leave_chess(player);
            return;
        }
        let table = self.chess.tables.get_mut(&board).expect("registered board");
        let Some(side) = table.game.color(player.actor.0) else {
            return;
        };
        if table.ids.is_none()
            || !table.game.started()
            || table.seats[side as usize].is_none_or(|s| s.0 != player)
        {
            return;
        }
        match request {
            ChessRequest::Move { from, to } if table.game.turn() == side => {
                match table.game.play(player.actor.0, from, to) {
                    Ok(turn) => self.chess.moved(board, turn),
                    Err(code) => self.chess.notify(board, player, ChessNotice::Move(code)),
                }
            }
            ChessRequest::Stalemate(offer) => {
                if table.game.stalemate(player.actor.0, offer)
                    && table.game.outcome().is_none()
                    && let Some((other, _)) = table.seats[side.opponent() as usize]
                {
                    self.chess
                        .notify(board, other, ChessNotice::Stalemate(side as i32, offer));
                }
            }
            // Pinned MovePassDelayed is empty. Out-of-turn moves are ignored.
            _ => {}
        }
        self.settle_chess(board);
    }
    fn chess_reachable(&self, player: CharacterBinding, board: EntityId, radius: f32) -> bool {
        if self.characters.entered_binding(player.actor) != Some(player)
            || self.world.is_in_portal_transit(player.actor)
        {
            return false;
        }
        let (Ok((a, p)), Ok((b, q))) = (
            self.world.actor_state(player.actor),
            self.world.actor_state(board),
        ) else {
            return false;
        };
        if a != b && !self.world.cells_share_visibility(a, b).unwrap_or(false) {
            return false;
        }
        bace_world::visibility_distance_squared(a, p.position(), b, q.position())
            .is_ok_and(|d| d + (p.position().z - q.position().z).powi(2) <= radius * radius)
    }
    fn approach_chess(&mut self, actor: EntityId) {
        let Some(mut work) = self.chess.approaches.remove(&actor) else {
            return;
        };
        let Approach {
            player,
            board,
            via_use,
            ..
        } = work;
        let valid = self.tick.saturating_sub(work.walk.started_tick) < 900
            && self.chess_reachable(player, board, 96.0);
        let close = valid && within_use_radius(&self.world, actor, board, USE_RADIUS) == Ok(true);
        if valid
            && !close
            && work
                .walk
                .advance(&mut self.world, actor, board, USE_RADIUS)
                .is_ok()
        {
            self.chess.approaches.insert(actor, work);
            return;
        }
        work.walk.stop(&mut self.world, actor);
        if !close
            || (!self.chess.tables.contains_key(&board) && self.chess.tables.len() >= MAX_BOARDS)
        {
            self.chess
                .notify(board, player, ChessNotice::Join(-1, via_use));
            return;
        }
        let tables = &mut self.chess.tables;
        if let std::collections::btree_map::Entry::Vacant(entry) = tables.entry(board) {
            self.chess.next = self.chess.next.wrapping_add(1).max(1);
            let token = self.chess.next;
            entry.insert(Table {
                token,
                game: ChessMatch::default(),
                seats: [None; 2],
                ai_start: None,
                next_check: self.tick.saturating_add(RANGE_TICKS),
                ids: None,
            });
            self.chess.events.push_back(ChessEvent::Prepare {
                board,
                token,
                tick: self.tick,
            });
        }
        let table = tables.get_mut(&board).expect("installed table");
        let Some(color) = table.game.join(actor.0) else {
            self.chess
                .notify(board, player, ChessNotice::Join(-1, via_use));
            return;
        };
        table.ai_start = None;
        table.seats[color as usize] = Some((player, via_use));
        self.chess.players.insert(actor, board);
        if table.ids.is_some() {
            self.chess.refresh(board);
            self.chess
                .notify(board, player, ChessNotice::Join(color as i32, via_use));
            self.chess.start(board);
        }
    }
    fn prepared_chess(
        &mut self,
        board: EntityId,
        token: u64,
        ai_delay: u16,
        ids: Option<[EntityId; 48]>,
    ) {
        let Some(table) = self
            .chess
            .tables
            .get(&board)
            .filter(|t| t.token == token && t.ids.is_none())
        else {
            if let Some(ids) = ids {
                self.chess.events.push_back(ChessEvent::Retire {
                    ids: Box::new(ids),
                    tick: self.tick,
                });
            }
            return;
        };
        let seats = table.seats;
        // Asset preparation can outlive a teleport or a region change.
        if ids.is_none()
            || seats.iter().flatten().any(|(player, _)| {
                !self.chess_reachable(*player, board, LEASH_RADIUS)
                    || within_use_radius(&self.world, player.actor, board, USE_RADIUS) != Ok(true)
            })
        {
            self.chess.tables.remove(&board);
            if let Some(ids) = ids {
                self.chess.events.push_back(ChessEvent::Retire {
                    ids: Box::new(ids),
                    tick: self.tick,
                });
            }
            for (player, via_use) in seats.into_iter().flatten() {
                self.chess.players.remove(&player.actor);
                self.chess
                    .notify(board, player, ChessNotice::Join(-1, via_use));
            }
            return;
        }
        let table = self.chess.tables.get_mut(&board).expect("checked table");
        table.ids = ids;
        table.ai_start = (ai_delay != 0 && seats[1].is_none())
            .then(|| self.tick.saturating_add(u64::from(ai_delay) * 30));
        self.chess.refresh(board);
        for color in SIDES {
            if let Some((player, via_use)) = seats[color as usize] {
                self.chess
                    .notify(board, player, ChessNotice::Join(color as i32, via_use));
            }
        }
        if seats[1].is_some() {
            self.chess.start(board);
        }
    }
}

impl Kernel {
    pub(super) fn leave_chess(&mut self, player: CharacterBinding) -> bool {
        if self
            .chess
            .approaches
            .get(&player.actor)
            .is_some_and(|a| a.player == player)
        {
            if !self.chess_room() {
                return false;
            }
            let work = self
                .chess
                .approaches
                .remove(&player.actor)
                .expect("checked approach");
            work.walk.stop(&mut self.world, player.actor);
            self.chess
                .notify(work.board, player, ChessNotice::Join(-1, work.via_use));
        }
        let Some(&board) = self.chess.players.get(&player.actor) else {
            return true;
        };
        if !self.chess_room() {
            return false;
        }
        let table = self.chess.tables.get_mut(&board).expect("indexed table");
        if !table.seats.iter().flatten().any(|s| s.0 == player) {
            return true;
        }
        table.game.quit(player.actor.0);
        self.settle_chess(board)
    }
    fn settle_chess(&mut self, board: EntityId) -> bool {
        let table = &self.chess.tables[&board];
        let Some(mut result) = table.game.outcome() else {
            return false;
        };
        if table.ids.is_none() {
            result = Outcome::Aborted;
        }
        let scored = result != Outcome::Aborted;
        if scored
            && table.seats.iter().flatten().any(|(p, _)| {
                !self.characters.chess_score_ready(*p)
                    || self.inventory.reserved(p.actor)
                    || self.npcs.reserved(p.actor)
                    || self.housing.reserved(p.actor)
            })
        {
            return false;
        }
        let table = self.chess.tables.remove(&board).expect("checked board");
        let scores = table.seats.map(|s| {
            s.and_then(|(p, _)| self.characters.ui(p.actor))
                .map_or([None; 4], |u| u.chess)
        });
        let ranks = result.ranks(scores[0][0].unwrap_or(1400), scores[1][0].unwrap_or(1400));
        for (index, seat) in table.seats.into_iter().enumerate() {
            let Some((player, via_use)) = seat else {
                continue;
            };
            self.chess.players.remove(&player.actor);
            if table.ids.is_none() {
                self.chess
                    .notify(board, player, ChessNotice::Join(-1, via_use));
                continue;
            }
            let score = scored.then(|| {
                let mut score = scores[index];
                score[1] = Some(score[1].unwrap_or(0).saturating_add(1));
                if result != Outcome::Draw {
                    score[0] = Some(ranks[index]);
                    let stat = if result as i32 == index as i32 { 2 } else { 3 };
                    score[stat] = Some(score[stat].unwrap_or(0).saturating_add(1));
                }
                self.characters.record_chess_score(player, score);
                score
            });
            self.chess
                .notify(board, player, ChessNotice::Over(result as i32, score));
        }
        if let Some(ids) = table.ids {
            for id in ids {
                self.chess.pieces.remove(&id);
            }
            self.chess.events.push_back(ChessEvent::Retire {
                ids: Box::new(ids),
                tick: self.tick,
            });
        }
        true
    }

    pub(super) fn step_chess(&mut self) {
        if self.chess.approaches.is_empty() && self.chess.tables.is_empty() {
            return;
        }
        let mut keys = [EntityId(0); MAX_BOARDS];
        let n = self.chess.approaches.len();
        for (dst, id) in keys.iter_mut().zip(self.chess.approaches.keys()) {
            *dst = *id;
        }
        for &actor in &keys[..n] {
            if !self.chess_room() {
                return;
            }
            self.approach_chess(actor);
        }
        let mut count = 0;
        let mut ai = None;
        for (&board, table) in &self.chess.tables {
            if ai.is_none()
                && (table.ai_start.is_some_and(|t| self.tick >= t)
                    || table.game.started() && table.game.player(table.game.turn()) == Some(0))
            {
                ai = Some(board);
            }
            if table.game.outcome().is_some() || self.tick >= table.next_check {
                keys[count] = board;
                count += 1;
            }
        }
        for &board in &keys[..count] {
            if !self.chess_room() {
                return;
            }
            let table = self.chess.tables.get_mut(&board).expect("due board");
            if table.game.outcome().is_some() {
                self.settle_chess(board);
                continue;
            }
            table.next_check = self.tick.saturating_add(RANGE_TICKS);
            let seats = table.seats;
            for (player, _) in seats.into_iter().flatten() {
                if !self.chess_reachable(player, board, LEASH_RADIUS) {
                    self.leave_chess(player);
                    break;
                }
            }
        }
        // A fixed budget keeps many simultaneous boards from scheduling a burst of searches.
        if let Some(board) = ai
            && self.chess_room()
            && let Some(table) = self.chess.tables.get_mut(&board)
        {
            if table.ai_start.take().is_some() && table.game.join_ai() {
                self.chess.refresh(board);
                self.chess.start(board);
            } else if let Some(turn) = table.game.ai_move() {
                self.chess.moved(board, turn);
                self.settle_chess(board);
            }
        }
    }
}

#[cfg(test)]
mod tests;
