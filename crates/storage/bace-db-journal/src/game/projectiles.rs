use super::{Error, Key as K, Transaction};
impl Transaction<'_> {
    pub fn reserve_projectiles(
        &mut self,
        epoch: u64,
        count: u16,
        reclaim: bool,
        retired: &[(u32, u16)],
    ) -> Result<Vec<(u32, u16)>, Error> {
        self.stage(|tx| {
            if !(1..=64).contains(&count)
                || retired.len() > count as usize
                || epoch == 0
                || tx.epoch()? != epoch
            {
                return Err(Error::OwnershipConflict);
            }
            let mut claims = Vec::new();
            if !retired.is_empty() {
                for &(id, instance) in retired {
                    if tx.required::<(u64, u16)>(K::Projectile(id))? != (epoch, instance) {
                        return Err(Error::OwnershipConflict);
                    }
                    let next = instance.checked_add(1).ok_or(Error::Full)?;
                    tx.put(K::Projectile(id), (epoch, next))?;
                    claims.push((id, next));
                }
            } else if reclaim {
                for key in tx.keys(
                    K::Flight(0, 0),
                    K::Flight(epoch - 1, u32::MAX),
                    count.into(),
                ) {
                    let K::Flight(_, id) = key else {
                        return Err(Error::Corrupt("projectile index"));
                    };
                    let (_, instance): (u64, u16) = tx.required(K::Projectile(id))?;
                    claims.push((id, instance.checked_add(1).ok_or(Error::Full)?));
                    tx.remove(key);
                }
            }
            if claims.is_empty() {
                claims.extend(
                    tx.allocate_dynamic_ids(count)?
                        .into_iter()
                        .map(|id| (id, 0)),
                )
            }
            for &(id, instance) in &claims {
                tx.put(K::Projectile(id), (epoch, instance))?;
                if instance == u16::MAX {
                    tx.remove(K::Flight(epoch, id))
                } else {
                    tx.put(K::Flight(epoch, id), ())?;
                }
            }
            claims.sort_unstable();
            Ok(claims)
        })
    }
}
