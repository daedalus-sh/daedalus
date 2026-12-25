//! The versions a server has proven (nix/tested/images.json, which says how one
//! gets there), as this agent was built with them, against what an app runs.
//!
//! An image is known by its fingerprint alone. One the list does not know (a
//! home's own choice, or proven after this agent was built) is left as it is:
//! nothing newer is offered for it, and nothing is ever put back.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::OnceLock;

use daedalus_plan::document::{App, Kind, Plan};
use serde::Deserialize;

use super::ContainerNewer;

#[derive(Debug, Deserialize)]
pub struct Tested {
    images: BTreeMap<String, Image>,
}

#[derive(Debug, Deserialize)]
pub struct Image {
    pub repository: String,
    pub tag: String,
    /// Of the list of builds, one a processor, where its maker has one.
    pub digest: String,
    /// What it downloads on each processor it has a build for, in MB.
    pub download: BTreeMap<String, u64>,
    /// The versions proven before it, which it may take over from.
    #[serde(default)]
    pub before: Vec<String>,
}

impl Image {
    /// As a plan and a host's lock name it.
    pub fn reference(&self) -> String {
        format!("{}:{}@{}", self.repository, self.tag, self.digest)
    }

    fn knows(&self, digest: &str) -> bool {
        self.digest == digest || self.before.iter().any(|b| b == digest)
    }
}

/// `repository:tag@digest`, the tag where there is one.
fn parts(image: &str) -> Option<(&str, Option<&str>, &str)> {
    let (name, digest) = image.split_once('@')?;
    Some(match name.rsplit_once(':') {
        Some((repository, tag)) if !tag.contains('/') => (repository, Some(tag), digest),
        _ => (name, None, digest),
    })
}

/// The list this agent was built with.
pub fn tested() -> &'static Tested {
    static LIST: OnceLock<Tested> = OnceLock::new();
    LIST.get_or_init(|| {
        let text = include_str!("../../../../nix/tested/images.json");
        serde_json::from_str(text).unwrap_or(Tested {
            images: BTreeMap::new(),
        })
    })
}

impl Tested {
    /// The proven image a module's `pin` stands for.
    pub fn pin(&self, pin: &str) -> Option<&Image> {
        self.images.get(pin)
    }

    /// The entry an app's image comes from. Two pins may share a repository:
    /// then the app's own, or none.
    fn of(&self, app: &str, image: &str) -> Option<&Image> {
        let (repository, _, digest) = parts(image)?;
        let mut all = self
            .images
            .iter()
            .filter(|(_, i)| i.repository == repository && i.knows(digest));
        let first = all.next()?;
        let Some(second) = all.next() else {
            return Some(first.1);
        };
        let own = |pin: &str| pin == app || pin.starts_with(&format!("{app}-"));
        let mut mine = [first, second]
            .into_iter()
            .chain(all)
            .filter(|(pin, _)| own(pin));
        mine.next()
            .filter(|_| mine.next().is_none())
            .map(|(_, i)| i)
    }

    /// The version an app says it runs: that of the part people open, or of
    /// its first.
    pub fn version(&self, id: &str, app: &App) -> Option<String> {
        let image = main(app)?;
        let (_, tag, digest) = parts(image)?;
        let proven = || self.of(id, image).filter(|i| i.digest == digest);
        tag.map(String::from)
            .or_else(|| proven().map(|i| i.tag.clone()))
    }

    /// Each run's proven image, where one of them is newer than what runs and
    /// all of them are known and have a build for `architecture`.
    fn newer_images(&self, id: &str, app: &App, architecture: &str) -> Option<Vec<&Image>> {
        let all = app.runs.values().map(|r| self.of(id, &r.image));
        let all: Vec<&Image> = all.collect::<Option<_>>()?;
        let runs = app.runs.values().zip(&all);
        let moves = runs
            .filter(|(r, i)| parts(&r.image).is_none_or(|(_, _, d)| d != i.digest))
            .count();
        let fits = all.iter().all(|i| i.download.contains_key(architecture));
        (moves > 0 && fits).then_some(all)
    }

    /// The proven version an app may move on to here.
    pub fn newer(&self, id: &str, app: &App, architecture: &str) -> Option<ContainerNewer> {
        let mut to = app.clone();
        self.renew(id, &mut to, architecture).then(|| {
            let keeps = |f: &daedalus_plan::document::Folder| f.kind != Kind::Cache;
            ContainerNewer {
                version: self.version(id, &to).unwrap_or_default(),
                changes_data: app.folders.values().any(keeps),
            }
        })
    }

    /// Put the proven images in `app`. False when there is nothing newer.
    fn renew(&self, id: &str, app: &mut App, architecture: &str) -> bool {
        let Some(all) = self.newer_images(id, app, architecture) else {
            return false;
        };
        let all: Vec<String> = all.into_iter().map(Image::reference).collect();
        for (run, image) in app.runs.values_mut().zip(all) {
            run.image = image;
        }
        true
    }

    /// `plan` with the app `id` on its proven version, and that version.
    pub fn updated(&self, plan: &Plan, id: &str, architecture: &str) -> Result<Plan, String> {
        let mut plan = plan.clone();
        let app = plan.apps.get_mut(id);
        let app = app.ok_or_else(|| format!("no app {id} runs on this computer"))?;
        let name = app.name.clone();
        if !self.renew(id, app, architecture) {
            return Err(format!("There is no newer tested version of {name}."));
        }
        Ok(plan)
    }

    /// How many proven versions came after this one.
    fn age(&self, id: &str, image: &str) -> Option<usize> {
        let (_, _, digest) = parts(image)?;
        let of = self.of(id, image)?;
        let before = || of.before.iter().position(|b| b == digest);
        (of.digest == digest)
            .then_some(0)
            .or_else(|| before().map(|n| n + 1))
    }

    /// Leave `app`, as a home orders it, on the versions it `had` here where
    /// those are the newer ones. What the list does not know is the home's to say.
    pub fn not_back(&self, id: &str, app: &mut App, had: &BTreeMap<String, String>) {
        let newer = app.runs.iter().map(|(run, r)| {
            let ages = (self.age(id, had.get(run)?)?, self.age(id, &r.image)?);
            Some(ages.0.cmp(&ages.1))
        });
        let newer: Option<Vec<Ordering>> = newer.collect();
        let back = newer
            .is_some_and(|all| all.contains(&Ordering::Less) && !all.contains(&Ordering::Greater));
        if back && had.len() == app.runs.len() {
            for (run, r) in &mut app.runs {
                r.image = had[run].clone();
            }
        }
    }

    /// Why an app cannot come here, when the list says so by itself: no build
    /// for this processor. Known without the internet.
    pub fn no_build(&self, id: &str, app: &App, architecture: &str) -> Option<String> {
        let lacks = |i: &&Image| !i.download.contains_key(architecture);
        let mut runs = app.runs.values().filter(|r| {
            let own = self.of(id, &r.image).filter(lacks);
            own.is_some_and(|i| parts(&r.image).is_some_and(|(_, _, d)| d == i.digest))
        });
        runs.next().map(|_| no_build(&app.name, architecture))
    }
}

/// The image of the part people open, or of the first.
fn main(app: &App) -> Option<&str> {
    let of = |address: &str| app.addresses.get(address).map(|a| a.run.as_str());
    let opened = app.route.as_ref().and_then(|r| of(&r.address));
    let opened = opened.or_else(|| app.addresses.values().next().map(|a| a.run.as_str()));
    let run = opened.and_then(|r| app.runs.get(r));
    run.or_else(|| app.runs.values().next())
        .map(|r| r.image.as_str())
}

pub fn no_build(name: &str, architecture: &str) -> String {
    format!(
        "{name} does not run on this computer: its maker has no build for its processor ({architecture})"
    )
}
