//! Keep outbound reports in the existing request journal. An unanswered
//! attempt prevents handoff and can only be resumed with a read. Do not
//! retain log output, API credentials or GitHub responses here.
use super::*;
use anyhow::{ensure, Result};

impl Ledger {
    pub fn unreported(&self, since: i64) -> Result<Vec<BuildRow>> {
        Ok(select(&self.db,"WHERE reported=0 AND state IN ('succeeded','failed','cancelled','superseded') AND updated_at>=?1 ORDER BY updated_at DESC,id DESC LIMIT 20",params![since])?)
    }
    pub fn latest_live_success(&self, r: &BuildRow) -> Result<Option<BuildRow>> {
        Ok(one(&self.db,"WHERE app_id=?1 AND lane=?2 AND publish='live' AND state='succeeded' ORDER BY created_at DESC,id DESC LIMIT 1",params![r.app_id,r.lane.word()])?)
    }
    pub fn report_pending(&self) -> Result<Vec<(String, String, String)>> {
        let mut s=self.db.prepare("SELECT target,key,intent FROM deploy_requests WHERE principal='scheduler' AND operation='github-report' AND outcome IS NULL ORDER BY at")?;
        let rows = s.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<super::Result<Vec<_>>>()?)
    }
    pub fn report_sent(&self, id: &str, step: &str) -> Result<bool> {
        Ok(self.db.query_row("SELECT EXISTS(SELECT 1 FROM deploy_requests WHERE principal='scheduler' AND operation='github-report' AND target=?1 AND outcome=?2)",params![id,step],|r|r.get(0))?)
    }

    pub fn begin_report(&mut self, r: &BuildRow, key: &str, intent: &str, at: i64) -> Result<()> {
        ensure!(self.db.execute("INSERT INTO deploy_requests(principal,operation,target,key,intent,at)
         SELECT 'scheduler','github-report',id,?2,?3,?4 FROM deploy_builds
         WHERE id=?1 AND reported=0 AND state=?5 AND updated_at=?6
           AND check_run_id IS ?7 AND deployment_id IS ?8
           AND NOT EXISTS (SELECT 1 FROM deploy_requests WHERE principal='scheduler' AND operation='github-report' AND target=?1 AND outcome IS NULL)",
         params![r.id,key,intent,at,r.state.word(),r.updated_at,r.check_run_id,r.deployment_id])?==1,"stale or pending report");
        Ok(())
    }

    /// Commit receipt and remote identity together. A newer host verdict
    /// still needs its own final report, even when an old reply arrives late.
    pub fn finish_report(
        &mut self,
        id: &str,
        key: &str,
        outcome: &str,
        check: Option<i64>,
        deploy: Option<i64>,
        done: Option<(&str, i64)>,
    ) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(tx.execute("UPDATE deploy_requests SET outcome=?3 WHERE principal='scheduler' AND operation='github-report' AND target=?1 AND key=?2 AND outcome IS NULL",params![id,key,outcome])?==1,"unknown report");
        ensure!(tx.execute("UPDATE deploy_builds SET check_run_id=coalesce(?2,check_run_id),deployment_id=coalesce(?3,deployment_id),
         reported=CASE WHEN state=?4 AND updated_at=?5 THEN 1 ELSE reported END
         WHERE id=?1 AND (check_run_id IS NULL OR ?2 IS NULL OR check_run_id=?2)
         AND (deployment_id IS NULL OR ?3 IS NULL OR deployment_id=?3)",params![id,check,deploy,done.map(|x|x.0),done.map(|x|x.1)])?==1,"changed report identity");
        tx.commit()?;
        Ok(())
    }
}
