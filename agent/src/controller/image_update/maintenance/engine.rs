//! The existing root unit survives replacement of the controller. Hold its
//! rebuild lock for the entire nested driver. Give watchdog steps their own
//! namespace so a pending outer effect can never consume an inner reply.
use super::*;
use daedalus_updates::engine::{Watch, Watchdog};

struct Guard<'a, S> {
    host: &'a mut StepHost<S>,
    journal: &'a mut File,
    started: Option<Effect>,
}

impl<S: Steps> Host for Guard<'_, S> {
    fn perform(&mut self, effect: &Effect) -> Result<Reply, Lost> {
        self.host.perform(effect)
    }

    fn inspect(&mut self, _: &Effect) -> Observation {
        Observation::Unknown
    }

    fn record(&mut self, entry: &Entry) -> Result<(), Lost> {
        append(self.journal, &json!({"watchdog":entry})).map_err(|_| Lost)?;
        match entry {
            Entry::Started(effect) => self.started = Some(effect.clone()),
            Entry::Replied(reply) => {
                let step = self.started.take().ok_or(Lost)?;
                if matches!(step, Effect::Revert { .. } | Effect::SwitchBack) && !reply.is_ok() {
                    // Never switch the failed revision again after a refused
                    // revert, or publish a rollback that did not complete.
                    return Err(Lost);
                }
            }
        }
        Ok(())
    }
}

pub(super) fn watchdog<S: Steps>(
    host: &mut StepHost<S>,
    journal: &mut File,
    watch: &Watch,
) -> Result<Reply, Lost> {
    if host.lock.is_none() || watch.probes == 0 {
        return Err(Lost);
    }
    let mut guard = Guard {
        host,
        journal,
        started: None,
    };
    let mut driver = Driver::start(Watchdog::new(watch.clone()));
    loop {
        match driver.step(&mut guard) {
            None => continue,
            Some(Progress::Finished(_)) => {
                let report = driver.machine().report().ok_or(Lost)?;
                append(guard.journal, &json!({"watchdogReport":report})).map_err(|_| Lost)?;
                return Ok(Reply::Watch(report));
            }
            Some(_) => return Err(Lost),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daedalus_updates::engine::Report;
    use std::{collections::VecDeque, fs};
    struct Scripted(VecDeque<Reply>, Vec<Effect>);
    impl Steps for Scripted {
        fn step(&mut self, input: &str, _: Option<u64>) -> Option<String> {
            self.1.push(serde_json::from_str(input).unwrap());
            Some(serde_json::to_string(&self.0.pop_front()?).unwrap())
        }
        fn status(&mut self, _: &str) -> bool {
            unreachable!()
        }
    }
    fn trial(replies: Vec<Reply>) -> (Option<Reply>, Vec<Effect>) {
        let dir = std::env::temp_dir().join(crate::util::mint_id());
        fs::create_dir(&dir).unwrap();
        let path = dir.join("journal");
        let mut journal = File::create(&path).unwrap();
        let mut host = StepHost::new(Scripted(replies.into(), vec![]), dir.join("lock"), None);
        let watch = Watch {
            url: "https://example.test".into(),
            commit: "a".repeat(40),
            from: "b".repeat(40),
            probes: 2,
        };
        assert!(watchdog(&mut host, &mut journal, &watch).is_err());
        assert!(host.acquire().is_ok());
        let effect = Effect::Watchdog(watch.clone());
        host.started = Some(effect.clone());
        let answer = watchdog(&mut host, &mut journal, &watch).ok();
        assert_eq!(host.started, Some(effect));
        assert!(File::open(dir.join("lock")).unwrap().try_lock().is_err());
        let data = fs::read_to_string(path).unwrap();
        assert_eq!(
            data.matches("watchdogReport").count(),
            usize::from(answer.is_some())
        );
        assert!(data.lines().count() >= host.steps.1.len());
        fs::remove_dir_all(dir).unwrap();
        (answer, host.steps.1)
    }
    #[test]
    fn probes_retry_without_replacing_the_same_generation_again() {
        let (answer, actions) = trial(vec![
            Reply::Ok,
            Reply::Text("503".into()),
            Reply::Text("200".into()),
        ]);
        assert_eq!(answer, Some(Reply::Watch(Report::Healthy)));
        assert!(matches!(
            actions.as_slice(),
            [
                Effect::Switch { attempt: 1 },
                Effect::Probe { attempt: 1, .. },
                Effect::Probe { attempt: 2, .. }
            ]
        ));
    }
    #[test]
    fn refuses_to_claim_unverified_rollback_or_repeat_an_unanswered_switch() {
        let err = Reply::Err("refused".into());
        let bad = Reply::Text("503".into());
        let (answer, actions) = trial(vec![
            Reply::Ok,
            bad.clone(),
            bad.clone(),
            Reply::Ok,
            Reply::Ok,
        ]);
        assert!(matches!(answer, Some(Reply::Watch(Report::Unhealthy(_)))));
        assert!(matches!(actions.last(), Some(Effect::SwitchBack)));
        let (answer, actions) = trial(vec![err.clone(), err.clone(), err.clone()]);
        assert!(answer.is_none());
        assert!(matches!(actions.last(), Some(Effect::Revert { .. })));
        assert!(trial(vec![Reply::Ok, bad.clone(), bad, Reply::Ok, err])
            .0
            .is_none());
        let (answer, actions) = trial(vec![]);
        assert!(answer.is_none());
        assert_eq!(actions, vec![Effect::Switch { attempt: 1 }]);
    }
}
