//! One app leaves this computer, and what it kept with it if a person says
//! that too. Both words are asked for by name: without the second, the data
//! stays where it is and the app finds it when it comes back.
//!
//! What goes with the data: the app's folders in the Daedalus folder, its
//! secrets and their notes, its networks, and its images no other app uses.
//! A folder a person picked is not Daedalus's: only the record of where it is
//! goes. It is written down first, so a cut anywhere is finished at the next
//! look (`recover`).

use std::collections::BTreeSet;

use super::render;
use super::runner::{Containers, Look, Machine};
use super::state::{nothing, Removing};
use crate::remove::room;
use std::time::Duration;

/// A big folder takes its time.
const WIPE: Duration = Duration::from_secs(60 * 60);

impl<M: Machine> Containers<M> {
    /// What an app has in the Daedalus folder: what it keeps, and what it
    /// makes again. Only names that were checked become a path.
    fn own_folders(&self, app: &str) -> Result<[String; 2], String> {
        if app.contains('/') || !render::path(&format!("/{app}")) {
            return Err(format!("{app} is not an app"));
        }
        let root = self.m.root();
        Ok(["apps", "cache"].map(|part| format!("{root}/{part}/{app}")))
    }

    fn runs(&self, app: &str) -> bool {
        let plan = self.state.current.as_ref();
        plan.is_some_and(|p| p.apps.contains_key(app))
    }

    /// The apps that are gone and whose data is still here.
    pub fn kept(&mut self) -> Vec<String> {
        let mut all: BTreeSet<String> = self.m.with_secrets().into_iter().collect();
        all.extend(self.state.folders.values().map(|made| made.app.clone()));
        all.retain(|app| !self.runs(app));
        all.into_iter().collect()
    }

    /// Why its data cannot go, if so: nothing is stopped then.
    fn stands(&mut self, app: &str) -> Result<(), String> {
        for dir in self.own_folders(app)? {
            let user = self
                .state
                .current
                .iter()
                .flat_map(|p| &p.apps)
                .find(|(id, a)| {
                    let uses = |name: &String, f| {
                        let places = std::collections::BTreeMap::new();
                        daedalus_plan::places::find(&self.m.root(), &places, id, name, f)
                            .is_ok_and(|found| render::overlap(&found.path, &dir))
                    };
                    *id != app && a.folders.iter().any(|(name, f)| uses(name, f))
                });
            if let Some((_, a)) = user {
                return Err(format!(
                    "{} uses a folder of it: remove that one first, or keep the data",
                    a.name
                ));
            }
            if let Look::Other(what) = self.m.look(&dir) {
                return Err(format!("{dir} {what}, so it is left as it is"));
            }
            if let Some(at) = self.m.mounted_in(&dir) {
                return Err(format!(
                    "another disk is connected at {at}, in its folder: disconnect it first"
                ));
            }
        }
        Ok(())
    }

    /// The bytes an app keeps here, by folder.
    fn sizes(&mut self, app: &str) -> Result<Vec<(String, u64)>, String> {
        let mut all = Vec::new();
        for dir in self.own_folders(app)? {
            if self.m.look(&dir) == Look::Nothing {
                continue;
            }
            let ask = ["unshare", "du", "-sx", "-B1", "--", &dir].map(String::from);
            let said = self.m.podman(&ask, None, WIPE)?;
            let bytes = said.split_whitespace().next().and_then(|n| n.parse().ok());
            all.push((dir, bytes.ok_or("the size of its data was not said")?));
        }
        Ok(all)
    }

    /// What of an app is here and what would become of it, in words. Nothing
    /// is changed.
    pub fn goes(&mut self, app: &str) -> Result<String, String> {
        self.here(app)?;
        let sizes = self.sizes(app)?;
        let mut said = match sizes.iter().map(|(_, bytes)| bytes).sum::<u64>() {
            _ if sizes.is_empty() => "It has no data here.".to_string(),
            bytes => {
                let at: Vec<&str> = sizes.iter().map(|(at, _)| at.as_str()).collect();
                format!("Its data is {} in {}.", room(bytes), at.join(" and "))
            }
        };
        if self.m.with_secrets().iter().any(|a| a == app) {
            said += " It has passwords and keys of its own, which go with its data.";
        }
        for at in self.picked(app)? {
            said += &format!(" {at} is yours and stays in either case.");
        }
        if let Err(why) = self.stands(app) {
            said += &format!(" Its data cannot go now: {why}.");
        }
        Ok(said)
    }

    fn here(&mut self, app: &str) -> Result<(), String> {
        self.own_folders(app)?;
        if self.runs(app) || self.kept().iter().any(|a| a == app) {
            return Ok(());
        }
        Err(format!("{app} is not on this computer"))
    }

    /// The folders a person picked for it.
    fn picked(&mut self, app: &str) -> Result<Vec<String>, String> {
        let places = self.m.places()?;
        let own = places.get(app).into_iter().flat_map(|f| f.values());
        Ok(own.map(|p| p.at.clone()).collect())
    }

    /// Take an app off this computer. What became of it, in words.
    pub fn remove_app(&mut self, app: &str, data: bool) -> Result<String, String> {
        self.here(app)?;
        if !data && !self.runs(app) {
            return Err(format!("{app} does not run here, and its data was kept"));
        }
        let plans = [&self.state.current, &self.state.previous];
        let name = plans.into_iter().flatten().find_map(|p| p.apps.get(app));
        let name = name.map_or(app.to_string(), |a| a.name.clone());
        let picked = self.picked(app)?;
        if data {
            self.stands(app)?;
        }
        self.state.removing = Some(Removing {
            app: app.into(),
            data,
        });
        self.save()?;
        self.finish_removing()?;
        let mut said = if data {
            format!("{name} is gone, and its data with it.")
        } else {
            let [keeps, _] = self.own_folders(app)?;
            format!("{name} is gone. Its data is in {keeps}: install it again and it is there.")
        };
        for at in picked {
            said += &format!(" {at} is yours and was not touched.");
        }
        Ok(said)
    }

    /// Go on with a removal, from wherever it was. True when there was one.
    pub(super) fn finish_removing(&mut self) -> Result<bool, String> {
        let Some(Removing { app, data }) = self.state.removing.clone() else {
            return Ok(false);
        };
        self.m.left(&app)?;
        if self.runs(&app) {
            let was = self.state.current.take().unwrap_or_else(|| nothing(""));
            let mut plan = was.clone();
            plan.apps.remove(&app);
            self.state.current = Some(plan);
            self.state.previous = Some(was);
        }
        if data {
            // Going back to it would start it on nothing.
            let has = |p: &daedalus_plan::document::Plan| p.apps.contains_key(&app);
            self.state.previous = self.state.previous.take().filter(|p| !has(p));
        }
        self.save()?;
        if let Some(plan) = self.state.current.clone() {
            self.prune(&plan)?;
        }
        if data {
            self.wipe(&app)?;
        }
        self.state.removing = None;
        self.save()?;
        Ok(true)
    }

    /// Everything an app that is off kept here.
    pub(super) fn wipe(&mut self, app: &str) -> Result<(), String> {
        self.stands(app)?;
        for dir in self.own_folders(app)? {
            if self.m.look(&dir) != Look::Nothing {
                // As the apps' own user, whose files they are: a link an app
                // left in it is removed, and never followed.
                let gone = ["unshare", "rm", "-rf", "--one-file-system", "--", &dir];
                self.m
                    .podman(&gone.map(String::from), None, WIPE)
                    .map_err(|e| format!("not all of its data is gone: {e}"))?;
            }
            let inside = format!("{dir}/");
            (self.state.folders).retain(|at, _| *at != dir && !at.starts_with(&inside));
        }
        self.m
            .forget_secrets(app)
            .map_err(|e| format!("its passwords and keys are not gone: {e}"))?;
        let mut places = self.m.places()?;
        if places.remove(app).is_some() {
            self.m.save_places(&places)?;
        }
        self.state.moved.remove(app);
        self.save()
    }
}
