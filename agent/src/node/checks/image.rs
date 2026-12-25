//! What an image takes to download, asked of where it is kept before any of it
//! is brought: podman 6 answers this for a list of images and refuses for one.
//! Only its manifests are read, a few kilobytes, as `podman pull` would first.

use std::time::Duration;

use serde::Deserialize;

/// One part of an image. Two images may share it, and then it is brought once.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct Layer {
    pub digest: String,
    pub size: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Manifest {
    layers: Vec<Layer>,
    manifests: Vec<One>,
}
#[derive(Deserialize)]
struct One {
    digest: String,
    platform: Option<Platform>,
}
#[derive(Deserialize)]
struct Platform {
    os: String,
    architecture: String,
}

/// What `layers` answers where the maker has no build for this processor.
pub const NO_BUILD: &str = "there is no build for this processor";

const KINDS: &str = "application/vnd.oci.image.index.v1+json, \
    application/vnd.docker.distribution.manifest.list.v2+json, \
    application/vnd.oci.image.manifest.v1+json, \
    application/vnd.docker.distribution.manifest.v2+json";
const LIMIT: Duration = Duration::from_secs(20);
const LONGEST: u64 = 4 << 20;

/// Where podman was told an image of some name really is.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Place {
    location: String,
    #[serde(default)]
    insecure: bool,
}

/// Where the manifests of `docker.io/library/postgres@sha256:…` are, and its
/// digest. `registries` is podman's own list, `podman info`'s `.Registries`.
fn parts<'a>(reference: &'a str, registries: &str) -> Option<(String, &'a str)> {
    let (name, digest) = reference.split_once('@')?;
    let told: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(registries).unwrap_or_default();
    let of = |prefix: &str| {
        let rest = name.strip_prefix(prefix)?;
        (rest.is_empty() || rest.starts_with('/')).then_some(rest)
    };
    let nearest = told
        .iter()
        .filter_map(|(prefix, place)| {
            let place: Place = serde_json::from_value(place.clone()).ok()?;
            Some((prefix.len(), of(prefix)?, place))
        })
        .max_by_key(|(long, ..)| *long);
    let (name, scheme) = match nearest {
        Some((_, rest, p)) => {
            let scheme = if p.insecure { "http" } else { "https" };
            (format!("{}{rest}", p.location), scheme)
        }
        None => (name.to_string(), "https"),
    };
    let (host, repository) = name.split_once('/')?;
    let host = match host {
        "docker.io" => "registry-1.docker.io",
        h => h,
    };
    Some((
        format!("{scheme}://{host}/v2/{repository}/manifests"),
        digest,
    ))
}

/// Where to ask for leave to read, from `WWW-Authenticate: Bearer realm="…",…`.
fn leave(header: &str) -> Option<String> {
    let rest = header.strip_prefix("Bearer ")?;
    // A comma inside quotes is part of the value (`scope="repository:a:pull,push"`).
    let mut of = std::collections::BTreeMap::new();
    let mut words = rest.split('"');
    while let (Some(key), Some(value)) = (words.next(), words.next()) {
        of.insert(key.trim_matches([',', ' ', '=']), value);
    }
    let realm = of.remove("realm").filter(|r| r.starts_with("https://"))?;
    let more: Vec<String> = of.iter().map(|(k, v)| format!("{k}={v}")).collect();
    Some(format!("{realm}?{}", more.join("&")))
}

struct Registry {
    http: ureq::Agent,
    token: Option<String>,
}

impl Registry {
    fn get(&mut self, url: &str) -> Result<String, String> {
        let ask = |r: &Self| -> Result<_, Box<ureq::Error>> {
            let mut q = r.http.get(url).timeout(LIMIT).set("Accept", KINDS);
            if let Some(t) = &r.token {
                q = q.set("Authorization", &format!("Bearer {t}"));
            }
            Ok(q.call()?)
        };
        let mut got = ask(self);
        if self.token.is_none() {
            if let Err(ureq::Error::Status(401, r)) = got.as_ref().map_err(|e| &**e) {
                let at = r.header("WWW-Authenticate").and_then(leave);
                self.token = Some(self.token(&at.ok_or("it asks for a password")?)?);
                got = ask(self);
            }
        }
        read(got.map_err(|e| said(&e))?)
    }

    fn token(&self, at: &str) -> Result<String, String> {
        let got = self.http.get(at).timeout(LIMIT).call();
        token(&read(got.map_err(|e| said(&e))?)?)
    }
}

/// Under one name, the other, or both.
fn token(text: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Leave {
        token: Option<String>,
        access_token: Option<String>,
    }
    let l: Leave = serde_json::from_str(text).map_err(|_| "it gave no leave")?;
    l.token
        .or(l.access_token)
        .ok_or_else(|| "it gave no leave".into())
}

fn said(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, _) => format!("it answered {code}"),
        ureq::Error::Transport(t) => t.kind().to_string(),
    }
}

fn read(r: ureq::Response) -> Result<String, String> {
    use std::io::Read;
    let mut text = String::new();
    let mut from = r.into_reader().take(LONGEST);
    from.read_to_string(&mut text).map_err(|e| e.to_string())?;
    Ok(text)
}

/// The manifest for `architecture`, or its layers when this is it.
fn choose(text: &str, architecture: &str) -> Result<Result<Vec<Layer>, String>, String> {
    let m: Manifest = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if !m.layers.is_empty() {
        return Ok(Ok(m.layers));
    }
    let own = m.manifests.into_iter().find(|o| {
        let p = o.platform.as_ref();
        p.is_some_and(|p| p.os == "linux" && p.architecture == architecture)
    });
    own.map(|o| Err(o.digest)).ok_or_else(|| NO_BUILD.into())
}

/// The layers of `reference` (`HOST/NAME@sha256:…`) on `architecture`.
pub fn layers(reference: &str, architecture: &str, registries: &str) -> Result<Vec<Layer>, String> {
    let (at, digest) = parts(reference, registries).ok_or("it has no whole name")?;
    let mut r = Registry {
        http: crate::http::agent(),
        token: None,
    };
    let at = |digest: &str| format!("{at}/{digest}");
    match choose(&r.get(&at(digest))?, architecture)? {
        Ok(layers) => Ok(layers),
        Err(own) => choose(&r.get(&at(&own))?, architecture)?
            .map_err(|_| "its list names another list".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Docker Hub answered for valkey, 2026-12-25; the digests cut short.
    const LIST: &str = r#"{"schemaVersion":2,"mediaType":"application/vnd.oci.image.index.v1+json","manifests":[
      {"mediaType":"application/vnd.oci.image.manifest.v1+json","size":1618,"digest":"sha256:22f2","platform":{"architecture":"amd64","os":"linux"}},
      {"mediaType":"application/vnd.oci.image.manifest.v1+json","size":1618,"digest":"sha256:c494","platform":{"architecture":"arm64","os":"linux"}},
      {"mediaType":"application/vnd.oci.image.manifest.v1+json","size":566,"digest":"sha256:0a0a","platform":{"architecture":"unknown","os":"unknown"}}]}"#;
    const ONE: &str = r#"{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json",
      "config":{"mediaType":"application/vnd.oci.image.config.v1+json","digest":"sha256:db4e","size":3139},
      "layers":[{"mediaType":"application/vnd.oci.image.layer.v1.tar+gzip","digest":"sha256:95e6","size":29929815},
                {"mediaType":"application/vnd.oci.image.layer.v1.tar+gzip","digest":"sha256:11aa","size":1200}]}"#;

    #[test]
    fn a_list_leads_to_this_computers_own_and_that_to_its_layers() {
        assert_eq!(choose(LIST, "arm64"), Ok(Err("sha256:c494".into())));
        let none = choose(LIST, "riscv64").unwrap_err();
        assert_eq!(none, NO_BUILD);
        let layers = choose(ONE, "amd64").unwrap().unwrap();
        assert_eq!(layers.iter().map(|l| l.size).sum::<u64>(), 29_931_015);
        assert!(choose("<html>", "amd64").is_err());
        assert!(choose("{}", "amd64").is_err());
    }

    #[test]
    fn leave_is_asked_where_the_registry_says_and_only_over_https() {
        let hub = r#"Bearer realm="https://auth.docker.io/token",service="registry.docker.io",scope="repository:valkey/valkey:pull""#;
        assert_eq!(
            leave(hub).unwrap(),
            "https://auth.docker.io/token?scope=repository:valkey/valkey:pull&service=registry.docker.io"
        );
        assert_eq!(leave(r#"Bearer realm="http://a/token""#), None);
        assert_eq!(leave("Basic realm=\"x\""), None);
    }

    #[test]
    fn leave_comes_under_one_name_the_other_or_both() {
        for text in [
            r#"{"token":"a"}"#,
            r#"{"access_token":"a","expires_in":300}"#,
            r#"{"token":"a","access_token":"a"}"#,
        ] {
            assert_eq!(token(text).unwrap(), "a", "{text}");
        }
        assert!(token("{}").is_err() && token("no").is_err());
    }

    /// The lists as `podman info` 6.2.1 answers them.
    #[test]
    fn an_image_is_asked_for_where_podman_would() {
        let at = |name: &str, told: &str| parts(&format!("{name}@sha256:ab"), told).unwrap().0;
        let valkey = "https://registry-1.docker.io/v2/valkey/valkey/manifests";
        assert_eq!(at("docker.io/valkey/valkey", ""), valkey);
        let hub = r#"{"docker.io":{"Prefix":"docker.io","Location":"docker.io","Insecure":false,
            "Mirrors":[{"Location":"mirror.gcr.io","Insecure":false}],"Blocked":false},"search":["docker.io"]}"#;
        assert_eq!(at("docker.io/valkey/valkey", hub), valkey);
        assert_eq!(at("ghcr.io/a/b", hub), "https://ghcr.io/v2/a/b/manifests");
        let own = r#"{"example.org":{"Location":"localhost:5000","Insecure":true},
            "example.org/far":{"Location":"far.example/deep","Insecure":false}}"#;
        assert_eq!(
            at("example.org/x", own),
            "http://localhost:5000/v2/x/manifests"
        );
        assert_eq!(
            at("example.org/far/x", own),
            "https://far.example/v2/deep/x/manifests"
        );
        assert_eq!(
            at("example.org.evil/x", own),
            "https://example.org.evil/v2/x/manifests"
        );
        assert!(parts("docker.io/valkey/valkey:8", hub).is_none());
    }

    /// Asks two real registries: `cargo test -- --ignored a_real_image`.
    #[test]
    #[ignore = "needs the internet"]
    fn a_real_image_has_a_size() {
        for (r, least) in [
            ("docker.io/valkey/valkey@sha256:4f4df4329a2987d49cc51196136f523cbba2f8bd331cca23a7d85ca058e2d28d", 40),
            ("ghcr.io/alexta69/metube@sha256:fe1db8c44aab65141376a7e4057fee1bc42e5ed3277cada2432cf83992566132", 200),
        ] {
            let all = layers(r, "amd64", "").unwrap();
            let mb = all.iter().map(|l| l.size).sum::<u64>() / 1_000_000;
            assert!(mb > least, "{r}: {mb} MB");
        }
    }
}
