//! The two computers of agent/e2e-meet.sh, and what its server needs.
//!
//!   two prepare <dir> <server name>      a certificate, a home's key, the config
//!   two invite  <dir> <server name>      shows the code in <dir>/code
//!   two join    <dir> <server name> <direct|relay|moves>   types it, then calls

use std::io::{Read, Write};
use std::net::Shutdown;
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{ensure, Context, Result};
use daedalus_core::identity::Identity;
use daedalus_core::meeting::{
    address::Address,
    code::Code,
    pass::{For, Pass},
    room::{self, Post},
    talk::{Answer, Me, System, Whose},
};
use daedalus_core::net::line::{How, Line, Relay, Setup};

const MB: usize = 20;

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs() as i64)
}

fn prepare(dir: &Path, name: &str) -> Result<()> {
    let made = rcgen::generate_simple_self_signed(vec![name.into()])?;
    std::fs::write(dir.join("ca.der"), made.cert.der())?;
    std::fs::write(dir.join("cert.pem"), made.cert.pem())?;
    std::fs::write(dir.join("key.pem"), made.signing_key.serialize_pem())?;
    let home = Identity::generate();
    std::fs::write(dir.join("home"), *home.seed())?;
    let at = |file: &str| dir.join(file);
    let config = serde_json::json!({
        "listen": "0.0.0.0:443",
        "url": format!("https://{name}"),
        "homes": [home.public_key_hex()],
        "tls": { "cert": at("cert.pem"), "key": at("key.pem"), "udp": "0.0.0.0:7842" },
    });
    std::fs::write(dir.join("config.json"), config.to_string())?;
    Ok(())
}

fn post(dir: &Path, name: &str) -> Result<impl Post> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(std::fs::read(dir.join("ca.der"))?.into())?;
    let provider = iroh_relay::tls::default_provider();
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let agent = ureq::builder().tls_config(Arc::new(tls)).build();
    let name = name.to_owned();
    Ok(move |path: &str, body: Vec<u8>| {
        let sent = agent
            .post(&format!("https://{name}{path}"))
            .timeout(Duration::from_secs(30))
            .send_bytes(&body);
        let answer = match sent {
            Ok(r) | Err(ureq::Error::Status(_, r)) => r,
            Err(e) => return Err(e.into()),
        };
        let status = answer.status();
        let mut body = vec![];
        answer.into_reader().read_to_end(&mut body)?;
        Ok((status, body))
    })
}

struct Computer {
    id: Identity,
    line: Line,
    url: String,
}
impl Computer {
    fn new(dir: &Path, name: &str, id: Identity) -> Result<Self> {
        let setup = Setup {
            address_key: *Identity::generate().seed(),
            port: Some(0),
            relays: vec![],
            roots: vec![std::fs::read(dir.join("ca.der"))?],
        };
        let line = Line::start(&id, setup)?;
        let url = format!("https://{name}");
        Ok(Self { id, line, url })
    }
    fn online(&self, pass: String) -> Result<()> {
        let started = Instant::now();
        self.line.set_relay(&Relay {
            url: self.url.clone(),
            pass: Some(pass),
        })?;
        ensure!(self.line.online(Duration::from_secs(20)), "no relay");
        println!("at the relay after {:?}", started.elapsed());
        Ok(())
    }
    fn address(&self) -> Result<Option<String>> {
        Ok(Some(Address::sign(&self.id, 1, self.line.reach())?))
    }
}

fn invite(dir: &Path, name: &str) -> Result<()> {
    let seed = std::fs::read(dir.join("home"))?;
    let home = Identity::from_seed(seed.try_into().ok().context("the home's key")?);
    let me = Computer::new(dir, name, home.clone())?;
    let line = |address: String| Pass::sign(&home, name, For::Line(address), now());
    me.online(line(me.line.address())?)?;
    let card = Me {
        id: &me.id,
        name: "studio",
        system: System::HERE,
        address: me.address()?,
    };
    let room = Pass::sign(&home, name, For::Room, now())?;
    let meeting = room::invite(post(dir, name)?, room, card, Code::typed, |code| {
        // Whole or not at all: the other side reads it as soon as it is there.
        let new = dir.join("code.new");
        std::fs::write(&new, code.show(name).as_bytes()).expect("the code");
        std::fs::rename(new, dir.join("code")).expect("the code");
    })?;
    let theirs = meeting.met.address.as_ref().context("no address")?;
    let pass = line(theirs.reach.address.clone())?;
    println!("met {:?}", meeting.met.card.name);
    let whose = Whose::Mine;
    let joined = meeting.answer(Answer {
        whose,
        pass: Some(pass),
    })?;
    let (tx, lines) = mpsc::channel();
    let tx = Mutex::new(tx);
    let theirs = joined.card.key.0;
    let speaks = Arc::new(move |key: &[u8; 32]| *key == theirs);
    me.line.answer(speaks, move |held| {
        drop(tx.lock().expect("lines").send(held))
    })?;
    let (_, mut call) = lines.recv()?.talks()?.recv()?;
    let mut bytes = 0;
    let mut part = vec![0; 1 << 16];
    loop {
        match call.read(&mut part)? {
            0 => break,
            n => bytes += n,
        }
    }
    call.write_all(&(bytes as u64).to_be_bytes())?;
    call.shutdown(Shutdown::Write)?;
    // Until the other side has it and leaves.
    while !call.held().ended() {
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("INVITER_OK {bytes} bytes");
    me.line.close();
    Ok(())
}

fn join(dir: &Path, name: &str, path: &str) -> Result<()> {
    let me = Computer::new(dir, name, Identity::generate())?;
    let code = loop {
        match std::fs::read_to_string(dir.join("code")) {
            Ok(code) => break code,
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let started = Instant::now();
    let card = Me {
        id: &me.id,
        name: "laptop",
        system: System::HERE,
        address: me.address()?,
    };
    let meeting = room::join(post(dir, name)?, Code::read(&code)?, card)?;
    println!("met {:?}", meeting.met.card.name);
    let joined = meeting.answer(Answer {
        whose: Whose::Mine,
        pass: None,
    })?;
    println!("joined in {:?}", started.elapsed());
    // Its pass came with the answer: until now no relay knew this computer.
    me.online(joined.pass.context("no pass")?)?;
    let started = Instant::now();
    let to = joined.address.context("no address")?;
    let line = me.line.dial(&to, Duration::from_secs(20))?;
    let mut call = line.open("bytes", Duration::from_secs(5))?;
    println!("connected in {:?}", started.elapsed());
    if path == "moves" {
        // One talk the whole time; the other side counts every byte of it.
        let mut sent = 0u64;
        for (says, how) in [
            ("on relay", How::Relay),
            ("then direct", How::Direct),
            ("back on relay", How::Relay),
        ] {
            let since = Instant::now();
            while line.how() != Some(how) {
                let waited = since.elapsed();
                ensure!(waited < Duration::from_secs(80), "never {says}");
                call.write_all(&[7; 1024])?;
                sent += 1024;
                std::thread::sleep(Duration::from_millis(20));
            }
            println!("{says}");
            println!("after {:?}", since.elapsed());
        }
        call.shutdown(Shutdown::Write)?;
        let mut back = [0; 8];
        call.read_exact(&mut back)?;
        ensure!(u64::from_be_bytes(back) == sent, "bytes lost");
        println!("JOINER_OK moves");
        me.line.close();
        return Ok(());
    }
    let how = Some(match path {
        "direct" => How::Direct,
        _ => How::Relay,
    });
    while line.how() != how {
        ensure!(started.elapsed() < Duration::from_secs(15), "never {path}");
        std::thread::sleep(Duration::from_millis(20));
        call.write_all(&[0])?;
    }
    println!("{path} after {:?}", started.elapsed());
    let started = Instant::now();
    let part = vec![7; 1 << 16];
    for _ in 0..MB * 16 {
        call.write_all(&part)?;
    }
    call.shutdown(Shutdown::Write)?;
    let mut back = [0; 8];
    call.read_exact(&mut back)?;
    ensure!(u64::from_be_bytes(back) as usize >= MB << 20, "bytes lost");
    ensure!(line.how() == how, "left the {path} path");
    let took = started.elapsed().as_secs_f64();
    println!("{MB} MB at {:.0} Mbit/s", MB as f64 * 8.39 / took);
    println!("JOINER_OK {path}");
    me.line.close();
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["prepare", dir, name] => prepare(dir.as_ref(), name),
        ["invite", dir, name] => invite(dir.as_ref(), name),
        ["join", dir, name, path] => join(dir.as_ref(), name, path),
        _ => anyhow::bail!("two prepare|invite|join <dir> <server name> [direct|relay|moves]"),
    }
}
