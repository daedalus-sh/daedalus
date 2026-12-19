//! Fixed requests from the owned build queue. No arbitrary caller payload,
//! selectors or verb. A transport failure is never a negative acknowledgement.
use super::{
    wire::{self, Outcome},
    Api, Capability, ErrorCode,
};
use daedalus_deploy::{
    actions::CancelAnswer,
    builds::{serialize_build_request, BuildRequest, BuildStatus},
    scheduler::{Follow, Start},
};

pub(super) fn legacy() -> bool {
    let key = "DAEDALUS_DEPLOY_GENERATION";
    [
        "DAEDALUS_DEPLOY_WRITER_GENERATION",
        "DAEDALUS_DEPLOY_EPOCH",
        "DAEDALUS_DEPLOY_SCHEDULER",
    ]
    .iter()
    .all(|k| std::env::var_os(k).is_none())
        && match std::env::var(key) {
            Err(std::env::VarError::NotPresent) => true,
            Ok(s) => s
                .parse::<i64>()
                .is_ok_and(|n| (1..=9_007_199_254_740_991).contains(&n) && n.to_string() == s),
            _ => false,
        }
}

impl Api {
    // Check at the typed door too. A stale caller cannot reach the helper
    // after a handoff or use a claim for another build of the same app.
    fn admitted_build(&self, id: &str, app: &str, sha: &str, starting: bool) -> bool {
        if self.has(Capability::Root).is_err() {
            return false;
        }
        let Ok(ledger) = self.deploy_writer() else {
            return false;
        };
        let Ok(Some((slot, _, run))) = ledger.pending_dispatch() else {
            return false;
        };
        if slot != id || (starting && run.is_some()) {
            return false;
        }
        matches!(ledger.get_build(id),Ok(Some(row)) if row.app==app && row.sha==sha && row.state.is_active())
    }

    pub(crate) fn start_owned_build(&self, req: &BuildRequest) -> Start {
        if !self.admitted_build(&req.id, &req.app, &req.sha, true) {
            // Another caller may already have consumed the slot.
            return Start::Unknown;
        }
        let p = wire::RootRun {
            verb: "build".into(),
            selectors: Default::default(),
            payload: Some(serialize_build_request(req)),
            detach: Some(true),
        };
        match self.root_run_as(p, None, None) {
            Ok(r) if r.verb == "build" && !r.run.is_empty() => match r.outcome {
                Some(Outcome::Refused) => Start::NotStarted {
                    detail: "the host refused the build".into(),
                },
                Some(Outcome::Failed) => Start::Unknown,
                _ => Start::Started { run: r.run },
            },
            _ => Start::Unknown,
        }
    }

    pub(crate) fn follow_owned_build(&self, run: &str) -> Follow {
        if self.has(Capability::Root).is_err() {
            return Follow::Unanswered;
        }
        match self.root_follow(wire::RootFollow {
            run: run.to_owned(),
            after: Some(u64::MAX),
        }) {
            Err(e) if e.code == ErrorCode::NotFound => Follow::Forgotten,
            Ok(r) if r.run.verb == "build" && r.run.run == run => match r.run.outcome {
                None => Follow::Running,
                // A relay error is recorded as Failed, indistinguishable here from
                // unit failure. Wait for the host's durable status in either case.
                Some(Outcome::Failed) => Follow::Unanswered,
                Some(answer) => Follow::Ended {
                    outcome: if answer == Outcome::Refused {
                        "refused"
                    } else {
                        "done"
                    }
                    .into(),
                    detail: String::new(),
                },
            },
            _ => Follow::Unanswered,
        }
    }

    pub(crate) fn stop_owned_build(&self, host: &BuildStatus) -> CancelAnswer {
        if !host.state.is_active() || !self.admitted_build(&host.id, &host.app, &host.sha, false) {
            return CancelAnswer {
                outcome: "refused".into(),
                detail: "the active build changed".into(),
            };
        }
        let p = wire::RootRun {
            verb: "build-cancel".into(),
            selectors: [("app".into(), host.app.clone())].into(),
            payload: None,
            detach: None,
        };
        let (outcome, detail) = match self.root_run_as(p, None, None).ok().and_then(|r| r.outcome) {
            Some(Outcome::Done) => ("done", "stopped"),
            Some(Outcome::Refused) => ("refused", "the host refused the stop"),
            _ => ("failed", "the stop was not confirmed"),
        };
        CancelAnswer {
            outcome: outcome.into(),
            detail: detail.into(),
        }
    }
}
