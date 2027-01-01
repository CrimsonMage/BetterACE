//! Exclusive transient-only aliases. No release into the general allocator.
use crate::{SqliteStore, StoreError, players::reserve_dynamic_ids};
use bace_types::{EntityId, ObjectGuid};
use sqlx::{QueryBuilder, Sqlite};
use std::time::Duration;

pub const PROJECTILE_QUARANTINE: Duration = Duration::from_secs(3 * 60 * 60);

/// The world owner returns this exact claim only after the visibility and
/// session barriers. The instance is persisted even if the child crashes.
#[derive(Debug, PartialEq, Eq)]
pub struct ProjectileLease {
    alias: EntityId,
    instance: u16,
    previous: Option<ObjectGuid>,
    epoch: u64,
}

pub struct RetiredProjectile {
    lease: ProjectileLease,
    retired_at: Duration,
}

impl ProjectileLease {
    pub fn alias(&self) -> EntityId {
        self.alias
    }
    pub fn instance(&self) -> u16 {
        self.instance
    }

    pub fn accepts(&self, guid: ObjectGuid) -> bool {
        guid.is_transient()
            && (guid.0 >> 32) == (0x8000_0000 | self.epoch)
            && self.previous.is_none_or(|old| guid > old)
    }

    pub fn retire(mut self, guid: ObjectGuid, now: Duration) -> Option<RetiredProjectile> {
        if !self.accepts(guid) || self.instance == u16::MAX {
            return None;
        }
        self.previous = Some(guid);
        Some(RetiredProjectile {
            lease: self,
            retired_at: now,
        })
    }
}

impl RetiredProjectile {
    pub fn mature(&self, now: Duration) -> bool {
        now.saturating_sub(self.retired_at) >= PROJECTILE_QUARANTINE
    }
}

impl SqliteStore {
    /// One bounded refill. Renew retired leases first, then reclaim abandoned
    /// epochs after a full grace period in this world, then reserve fresh IDs.
    /// A short recycled batch is useful even at the dynamic high-water limit.
    pub async fn claim_projectile_aliases(
        &self,
        epoch: u64,
        uptime: Duration,
        count: u16,
        retired: Vec<RetiredProjectile>,
    ) -> Result<Vec<ProjectileLease>, StoreError> {
        if !(1..=0x7fff_ffff).contains(&epoch)
            || !(1..=64).contains(&count)
            || retired.len() > usize::from(count)
            || retired
                .iter()
                .any(|r| r.lease.epoch != epoch || !r.mature(uptime))
        {
            return Err(StoreError::Invalid("projectile reservation"));
        }
        if let Some(game) = &self.game {
            let prior: Vec<_> = retired
                .iter()
                .map(|r| (r.lease.alias.0, r.lease.instance))
                .collect();
            let rows = game
                .call(move |tx| {
                    tx.reserve_projectiles(epoch, count, uptime >= PROJECTILE_QUARANTINE, &prior)
                })
                .await?;
            return Ok(rows
                .into_iter()
                .map(|(id, instance)| ProjectileLease {
                    epoch,
                    instance,
                    alias: EntityId(id),
                    previous: retired
                        .iter()
                        .find(|r| r.lease.alias.0 == id)
                        .and_then(|r| r.lease.previous),
                })
                .collect());
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let current: i64 =
            sqlx::query_scalar("SELECT epoch FROM world_execution_epoch WHERE singleton")
                .fetch_one(&mut *tx)
                .await?;
        if current != epoch as i64 {
            return Err(StoreError::OwnershipConflict);
        }
        let mut claims = Vec::with_capacity(usize::from(count));
        if !retired.is_empty() {
            let mut query = QueryBuilder::<Sqlite>::new(
                "UPDATE projectile_aliases SET instance=instance+1 WHERE epoch=",
            );
            query.push_bind(current).push(" AND (alias,instance) IN (");
            query.push_values(&retired, |mut row, old| {
                row.push_bind(i64::from(old.lease.alias.0))
                    .push_bind(i64::from(old.lease.instance));
            });
            query.push(")");
            if query.build().execute(&mut *tx).await?.rows_affected() != retired.len() as u64 {
                return Err(StoreError::OwnershipConflict);
            }
            claims.extend(retired.into_iter().map(|r| {
                let mut lease = r.lease;
                lease.instance += 1;
                lease
            }));
        } else if uptime >= PROJECTILE_QUARANTINE {
            let prior: Vec<(i64, i64)> = sqlx::query_as(
                "UPDATE projectile_aliases SET epoch=?1, instance=instance+1
                 WHERE alias IN (SELECT alias FROM projectile_aliases
                   WHERE epoch<?1 AND instance<65535 ORDER BY epoch,alias LIMIT ?2)
                 RETURNING alias,instance",
            )
            .bind(current)
            .bind(i64::from(count))
            .fetch_all(&mut *tx)
            .await?;
            for (alias, instance) in prior {
                claims.push(ProjectileLease {
                    alias: EntityId(alias as u32),
                    instance: instance as u16,
                    previous: None,
                    epoch,
                });
            }
        }
        if claims.is_empty() {
            let Some(ids) = reserve_dynamic_ids(&mut tx, 1..=usize::from(count)).await? else {
                tx.commit().await.map_err(crate::store::commit_error)?;
                return Err(StoreError::Invalid(
                    "dense imported projectile IDs; retry allocation",
                ));
            };
            let mut insert = QueryBuilder::<Sqlite>::new(
                "INSERT INTO projectile_aliases(alias,epoch,instance) ",
            );
            insert.push_values(&ids, |mut row, alias| {
                row.push_bind(i64::from(*alias))
                    .push_bind(current)
                    .push_bind(0);
            });
            insert.build().execute(&mut *tx).await?;
            claims.extend(ids.into_iter().map(|id| ProjectileLease {
                alias: EntityId(id),
                instance: 0,
                previous: None,
                epoch,
            }));
        }
        tx.commit().await.map_err(crate::store::commit_error)?;
        claims.sort_unstable_by_key(|lease| lease.alias);
        Ok(claims)
    }
}

#[cfg(test)]
mod tests;
