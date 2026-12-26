use super::*;

#[derive(Clone)]
pub struct RemoteDevice {
    pub id: String,
    pub installation: String,
    pub label: String,
    pub owner_client: String,
    pub base_profile: i64,
    pub owner_binding: [u8; 32],
    pub owner_session: Option<[u8; 32]>,
    pub credential_digest: [u8; 32],
    pub generation: i64,
    pub last_profile: Option<i64>,
    pub last_seen: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemotePermission {
    pub play: bool,
    pub control: bool,
}

impl Library {
    /// The caller must validate the owner's current authenticated grant first.
    /// A new installation never inherits permissions from an earlier enrollment.
    pub fn insert_remote_device(&self, d: &RemoteDevice) -> Result<bool> {
        self.db.execute(
            "INSERT INTO remote_devices(id,installation,label,owner_client,base_profile,owner_binding,owner_session,credential_digest)
             SELECT ?1,?2,?3,?4,?5,?6,?7,?8
             WHERE (SELECT count(*) FROM remote_devices WHERE revoked IS NULL)<128",
            params![d.id,d.installation,d.label,d.owner_client,d.base_profile,
                &d.owner_binding[..],d.owner_session.as_ref().map(|v| &v[..]),&d.credential_digest[..]],
        ).map(|n| n == 1)
    }

    pub fn remote_devices(&self) -> Result<Vec<RemoteDevice>> {
        let mut stmt = self.db.prepare(
            "SELECT id,installation,label,owner_client,base_profile,owner_binding,owner_session,credential_digest,generation,last_profile,last_seen
             FROM remote_devices WHERE revoked IS NULL ORDER BY id LIMIT 128")?;
        let rows = stmt.query_map([], |r| {
            Ok(RemoteDevice {
                id: r.get(0)?,
                installation: r.get(1)?,
                label: r.get(2)?,
                owner_client: r.get(3)?,
                base_profile: r.get(4)?,
                owner_binding: r.get(5)?,
                owner_session: r.get(6)?,
                credential_digest: r.get(7)?,
                generation: r.get(8)?,
                last_profile: r.get(9)?,
                last_seen: r.get(10)?,
            })
        })?;
        rows.collect()
    }

    pub fn remote_device_current(&self, id: &str, generation: i64) -> Result<bool> {
        self.db.query_row("SELECT EXISTS(SELECT 1 FROM remote_devices WHERE id=?1 AND generation=?2 AND revoked IS NULL)",
            params![id,generation],|r|r.get(0))
    }

    pub fn touch_remote_device(&self, id: &str, generation: i64, profile: i64) -> Result<bool> {
        self.db
            .execute(
                "UPDATE remote_devices SET last_profile=?3,last_seen=unixepoch()
            WHERE id=?1 AND generation=?2 AND revoked IS NULL",
                params![id, generation, profile],
            )
            .map(|n| n == 1)
    }

    pub fn rename_remote_device(&self, id: &str, generation: i64, label: &str) -> Result<bool> {
        self.db.execute("UPDATE remote_devices SET label=?3 WHERE id=?1 AND generation=?2 AND revoked IS NULL",
            params![id,generation,label]).map(|n|n==1)
    }

    pub fn remote_agent_current(&self, id: &str, generation: i64) -> Result<bool> {
        self.db.query_row("SELECT EXISTS(SELECT 1 FROM remote_agents WHERE id=?1 AND generation=?2 AND revoked IS NULL)",
            params![id,generation],|r|r.get(0))
    }

    pub fn remote_agent_device_ids(&self, id: &str, generation: i64) -> Result<Vec<String>> {
        let mut stmt=self.db.prepare("SELECT DISTINCT g.device FROM remote_agent_grants g
            JOIN remote_agents a ON a.id=g.agent JOIN remote_devices d ON d.id=g.device
            WHERE g.agent=?1 AND a.generation=?2 AND a.revoked IS NULL AND d.revoked IS NULL LIMIT 128")?;
        let rows = stmt.query_map(params![id, generation], |r| r.get(0))?;
        rows.collect()
    }

    pub fn remote_agent_labels(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self.db.prepare(
            "SELECT id,label FROM remote_agents WHERE revoked IS NULL ORDER BY id LIMIT 128",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub fn rotate_remote_agent(&self, id: &str, digest: &[u8; 32]) -> Result<bool> {
        self.db
            .execute(
                "UPDATE remote_agents SET credential_digest=?2,generation=generation+1
            WHERE id=?1 AND revoked IS NULL",
                params![id, &digest[..]],
            )
            .map(|n| n == 1)
    }

    pub fn remove_remote_permission(
        &self,
        agent: &str,
        device: &str,
        profile: i64,
    ) -> Result<bool> {
        self.db
            .execute(
                "DELETE FROM remote_agent_grants WHERE agent=?1 AND device=?2 AND profile=?3",
                params![agent, device, profile],
            )
            .map(|n| n == 1)
    }

    /// Generation and current digest are a compare-and-swap guard. The server
    /// authenticates the old digest in constant time before invoking this method.
    pub fn rotate_remote_device(
        &self,
        id: &str,
        generation: i64,
        old: &[u8; 32],
        new: &[u8; 32],
    ) -> Result<bool> {
        self.db
            .execute(
                "UPDATE remote_devices SET credential_digest=?4,generation=generation+1
            WHERE id=?1 AND generation=?2 AND credential_digest=?3 AND revoked IS NULL",
                params![id, generation, &old[..], &new[..]],
            )
            .map(|n| n == 1)
    }

    pub fn revoke_remote_device(&self, id: &str) -> Result<bool> {
        let tx = self.db.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE remote_devices SET revoked=unixepoch(),generation=generation+1
            WHERE id=?1 AND revoked IS NULL",
            [id],
        )? == 1;
        tx.execute("DELETE FROM remote_agent_grants WHERE device=?1", [id])?;
        tx.commit()?;
        Ok(changed)
    }

    pub fn insert_remote_agent(&self, id: &str, label: &str, digest: &[u8; 32]) -> Result<bool> {
        self.db
            .execute(
                "INSERT INTO remote_agents(id,label,credential_digest)
            SELECT ?1,?2,?3 WHERE (SELECT count(*) FROM remote_agents WHERE revoked IS NULL)<128",
                params![id, label, &digest[..]],
            )
            .map(|n| n == 1)
    }

    pub fn remote_agents(&self) -> Result<Vec<(String, [u8; 32], i64)>> {
        let mut stmt = self.db.prepare(
            "SELECT id,credential_digest,generation FROM remote_agents
            WHERE revoked IS NULL ORDER BY id LIMIT 128",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect()
    }

    pub fn revoke_remote_agent(&self, id: &str) -> Result<bool> {
        let tx = self.db.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE remote_agents SET revoked=unixepoch(),generation=generation+1
            WHERE id=?1 AND revoked IS NULL",
            [id],
        )? == 1;
        tx.execute("DELETE FROM remote_agent_grants WHERE agent=?1", [id])?;
        tx.commit()?;
        Ok(changed)
    }

    /// A scope can be granted only for a current device and agent. Validate
    /// the live owner/profile binding again at every server authorization check.
    pub fn set_remote_permission(
        &self,
        agent: &str,
        device: &str,
        profile: i64,
        permission: RemotePermission,
    ) -> Result<bool> {
        self.db.execute("INSERT INTO remote_agent_grants(agent,device,profile,can_play,can_control)
            SELECT a.id,d.id,?3,?4,?5 FROM remote_agents a CROSS JOIN remote_devices d
            WHERE a.id=?1 AND d.id=?2 AND a.revoked IS NULL AND d.revoked IS NULL
            AND (d.base_profile=?3 OR EXISTS(SELECT 1 FROM client_profiles p
                WHERE p.client=d.owner_client AND p.base_profile=d.base_profile AND p.profile=?3))
            ON CONFLICT(agent,device,profile) DO UPDATE SET can_play=excluded.can_play,can_control=excluded.can_control",
            params![agent,device,profile,permission.play,permission.control]).map(|n| n==1)
    }

    pub fn remote_permission(
        &self,
        agent: &str,
        device: &str,
        profile: i64,
    ) -> Result<Option<RemotePermission>> {
        self.db.query_row("SELECT g.can_play,g.can_control FROM remote_agent_grants g
            JOIN remote_agents a ON a.id=g.agent JOIN remote_devices d ON d.id=g.device
            WHERE g.agent=?1 AND g.device=?2 AND g.profile=?3 AND a.revoked IS NULL AND d.revoked IS NULL
            AND (d.base_profile=?3 OR EXISTS(SELECT 1 FROM client_profiles p
                WHERE p.client=d.owner_client AND p.base_profile=d.base_profile AND p.profile=?3))",
            params![agent,device,profile], |r| Ok(RemotePermission { play:r.get(0)?,control:r.get(1)? })).optional()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remote_credentials_are_isolated_and_revocable() {
        let db = Library::memory().unwrap();
        let profile = db.profile("account", "Default").unwrap();
        let other = db.profile("other", "Default").unwrap();
        let device = RemoteDevice {
            id: "tv1".into(),
            installation: "install1".into(),
            label: "TV".into(),
            owner_client: "client".into(),
            base_profile: profile,
            owner_binding: [1; 32],
            owner_session: None,
            credential_digest: [2; 32],
            generation: 1,
            last_profile: None,
            last_seen: None,
        };
        assert!(db.insert_remote_device(&device).unwrap());
        let mut second = device.clone();
        second.id = "tv2".into();
        second.installation = "install2".into();
        second.credential_digest = [3; 32];
        assert!(db.insert_remote_device(&second).unwrap());
        assert!(db.insert_remote_agent("agent", "Agent", &[4; 32]).unwrap());
        let allowed = RemotePermission {
            play: true,
            control: false,
        };
        assert_eq!(db.remote_permission("agent", "tv1", profile).unwrap(), None);
        assert!(!db
            .set_remote_permission("agent", "tv1", other, allowed)
            .unwrap());
        assert!(db
            .set_remote_permission("agent", "tv1", profile, allowed)
            .unwrap());
        assert_eq!(
            db.remote_permission("agent", "tv1", profile).unwrap(),
            Some(allowed)
        );
        assert_eq!(db.remote_permission("agent", "tv2", profile).unwrap(), None);
        assert!(!db
            .rotate_remote_device("tv1", 1, &[9; 32], &[5; 32])
            .unwrap());
        assert!(db
            .rotate_remote_device("tv1", 1, &[2; 32], &[5; 32])
            .unwrap());
        assert!(!db
            .rotate_remote_device("tv1", 1, &[2; 32], &[6; 32])
            .unwrap());
        assert_eq!(db.remote_devices().unwrap()[0].generation, 2);
        assert!(db.revoke_remote_device("tv1").unwrap());
        assert_eq!(db.remote_permission("agent", "tv1", profile).unwrap(), None);
        assert!(!db
            .set_remote_permission("agent", "tv1", profile, allowed)
            .unwrap());
        assert!(db
            .set_remote_permission("agent", "tv2", profile, allowed)
            .unwrap());
        assert!(db.revoke_remote_agent("agent").unwrap());
        assert_eq!(db.remote_permission("agent", "tv2", profile).unwrap(), None);
        assert!(db.remote_agents().unwrap().is_empty());
    }
}
