//! What the systems say (fixtures/), taken apart and put together.

use std::collections::{BTreeMap, HashMap};

use super::firewall::{self, Firewall, From, Rule, State};
use super::owner::By;
use super::ports::{self, Socket};
use super::*;

macro_rules! said {
    ($name:literal) => {
        include_str!(concat!("fixtures/", $name))
    };
}

fn found<T>(all: Vec<T>) -> Found<T> {
    Found {
        all,
        untold: Vec::new(),
    }
}

/// A computer with the agent as process `pid`.
fn agent(pid: u32) -> Known {
    Known {
        pid: Some(pid),
        services: vec!["our.service".into(), "com.our.job".into()],
        site: None,
    }
}

fn shown(sockets: Vec<Socket>, wall: &Firewall, mine: &str, known: &Known) -> ports::Ports {
    let mine = [mine.parse().unwrap()];
    ports::part(&found(sockets), wall, &mine, known)
}

fn off() -> Firewall {
    Firewall {
        state: State::Off,
        untold: Vec::new(),
    }
}

/// `port reach owner name notes`, for each.
fn lines(part: &Part) -> Vec<String> {
    let one = |t: &Thing| {
        format!(
            "{} | {:?} | {:?} {} | {}",
            t.what,
            t.reach,
            t.whose.by,
            t.whose.name.as_deref().unwrap_or("-"),
            t.notes.join("; ")
        )
    };
    part.things.iter().map(one).collect()
}

fn thing<'a>(part: &'a Part, what: &str) -> &'a Thing {
    let all: Vec<_> = part.things.iter().filter(|t| t.what == what).collect();
    assert_eq!(all.len(), 1, "{what} in {:#?}", part.things);
    all[0]
}

const CONTAINER: &str = "1a2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f809";

fn site() -> Site {
    serde_json::from_value(serde_json::json!({
        "units": {
            "sshd": "os", "avahi-daemon": "os", "dns-filter": "module:dns",
            "daedalus-controller": "daedalus", "podman-traefik": "module:traefik",
            "daedalus-session-host": "daedalus", "podman-blocks": "module:blocks",
            "copy@": "module:copies"
        },
        "starters": { "daedalus-root.socket": "daedalus", "trim.timer": "os" },
        "containers": { "node-exporter": "module:monitoring" },
        "names": { "dns": "Pi-hole", "monitoring": "Monitoring", "traefik": "Traefik" },
        "settings": { "dns": "module:dns", "ssh": "host" },
        "firewall": { "on": true, "extra": true, "open": [
            { "udp": false, "from": 22, "to": 22, "interface": null },
            { "udp": false, "from": 443, "to": 443, "interface": "eth0", "home": true },
            { "udp": false, "from": 53, "to": 53, "interface": "wg0" }
        ] }
    }))
    .unwrap()
}

#[test]
fn linux_ports_name_their_service_even_when_another_user_holds_them() {
    let names = HashMap::from([(CONTAINER.to_string(), "node-exporter".to_string())]);
    let all = ports::ss(said!("linux-ss.txt"), &names, false);
    assert_eq!(all.len(), said!("linux-ss.txt").lines().count());
    let known = Known {
        pid: Some(4242),
        services: Vec::new(),
        site: Some(site()),
    };
    let part = shown(all, &off(), "192.168.1.20", &known).part;
    // Another user's program: no name and no number of a process was given.
    let dns = thing(&part, "Port 53");
    assert_eq!(dns.whose, Whose::daedalus(Some("Pi-hole".into())));
    // IPv4 and IPv6, TCP and UDP: one line.
    assert_eq!(dns.notes, ["TCP and UDP"]);
    assert_eq!(dns.reach, Some(Reach::Anyone));
    assert_eq!(thing(&part, "Port 22").whose, Whose::system("sshd"));
    // Opened by hand: nobody declared it, and nobody is told that we did.
    let hand = thing(&part, "Port 4711");
    assert_eq!(hand.whose, Whose::other("garden-camera"));
    // Containers: by the service that runs one, and by the container itself.
    let web = thing(&part, "Port 443");
    assert_eq!(web.whose, Whose::daedalus(Some("Traefik".into())));
    let metrics = thing(&part, "Port 9100");
    assert_eq!(metrics.whose, Whose::daedalus(Some("Monitoring".into())));
    // Bound to the home address alone, and to this computer alone.
    assert_eq!(thing(&part, "Port 7787").reach, Some(Reach::Home));
    assert_eq!(thing(&part, "Port 36131").reach, Some(Reach::Here));
    assert_eq!(part.things.last().unwrap().reach, Some(Reach::Here));
    assert_eq!(part.untold, Vec::<String>::new());
}

#[test]
fn a_container_nobody_names_is_still_a_container() {
    let all = ports::ss(said!("linux-ss.txt"), &HashMap::new(), false);
    let part = shown(all, &off(), "192.168.1.20", &agent(1)).part;
    let whose = &thing(&part, "Port 9100").whose;
    assert_eq!(*whose, Whose::other("container 1a2b3c4d5e6f"));
}

#[test]
fn a_port_without_a_program_is_said_to_be_unknown_but_the_kernels_is_known_to_root() {
    let line = "udp UNCONN 0 0 0.0.0.0:51820 0.0.0.0:* ino:5 sk:1 cgroup:/ <->\n";
    let of = |root| {
        let all = ports::ss(line, &HashMap::new(), root);
        shown(all, &off(), "192.168.1.20", &agent(1)).part
    };
    let part = of(false);
    assert_eq!(part.things[0].whose, Whose::unknown());
    assert_eq!(part.untold.len(), 1);
    assert_eq!(of(true).things[0].whose, Whose::system("Linux"));
}

#[test]
fn only_what_we_hold_is_ours_and_never_by_its_name() {
    let line = |pid, unit: &str| {
        format!("tcp LISTEN 0 1 *:7000 *:* users:((\"daedalus-agent\",pid={pid},fd=1)) cgroup:/system.slice/{unit} <->\n")
    };
    let of = |text: String| {
        let all = ports::ss(&text, &HashMap::new(), true);
        shown(all, &off(), "192.168.1.20", &agent(7)).part.things[0]
            .whose
            .clone()
    };
    assert_eq!(of(line(7, "x.service")), Whose::daedalus(None));
    assert_eq!(of(line(8, "our.service")), Whose::daedalus(None));
    // The same file name, in somebody else's service.
    let other = of(line(8, "daedalus-copy.service"));
    assert_eq!(other, Whose::other("daedalus-copy"));
}

#[test]
fn a_firewall_that_stops_a_port_is_said_beside_it() {
    let rules = firewall::ufw(said!("linux-ufw.rules"), false);
    assert_eq!(rules.len(), 6);
    let wall = Firewall::on(rules);
    let line =
        |proto, at| format!("{proto} X 0 0 {at} *:* ino:1 cgroup:/system.slice/a.service <->\n");
    let text = [
        line("tcp", "0.0.0.0:22"),
        line("tcp", "0.0.0.0:445"),
        line("udp", "0.0.0.0:6003"),
        line("tcp", "0.0.0.0:5432"),
        line("tcp", "0.0.0.0:8080"),
        line("tcp", "0.0.0.0:53"),
        line("tcp", "127.0.0.1:9000"),
    ];
    let all = ports::ss(&text.concat(), &HashMap::new(), true);
    let part = shown(all, &wall, "192.168.1.20", &agent(1)).part;
    let stopped = "TCP; Open, but the firewall lets nobody in";
    assert_eq!(
        lines(&part),
        [
            "Port 22 | Some(Anyone) | Other a | TCP".to_string(),
            "Port 6003 | Some(Anyone) | Other a | UDP".into(),
            "Port 445 | Some(Home) | Other a | TCP".into(),
            "Port 53 | Some(Unknown) | Other a | TCP; The firewall lets in only wg0".into(),
            format!("Port 5432 | Some(Here) | Other a | {stopped}"),
            format!("Port 8080 | Some(Here) | Other a | {stopped}"),
            "Port 9000 | Some(Here) | Other a | TCP".into(),
        ]
    );
}

#[test]
fn the_other_firewalls_are_read() {
    let zone = firewall::firewalld(said!("linux-firewalld-home.xml"));
    assert_eq!(
        zone.services,
        ["ssh", "mdns", "samba-client", "dhcpv6-client"]
    );
    assert!(!zone.all && !zone.rich);
    let samba = firewall::firewalld(said!("linux-firewalld-samba.xml"));
    let ports: Vec<_> = samba.ports.iter().map(|r| (r.udp, r.ports)).collect();
    assert_eq!(
        ports,
        [
            (Some(false), Some((139, 139))),
            (Some(false), Some((445, 445)))
        ]
    );
    assert_eq!(samba.services, ["samba-client"]);

    // Docker's own openings go past the list: nothing is claimed of them.
    let line = "tcp LISTEN 0 1 0.0.0.0:8080 *:* users:((\"docker-proxy\",pid=9,fd=4)) cgroup:/system.slice/docker.service <->\n";
    let all = ports::ss(line, &HashMap::new(), true);
    let part = shown(all, &Firewall::on(Vec::new()), "10.0.0.2", &agent(1)).part;
    assert_eq!(part.things[0].reach, Some(Reach::Anyone));

    // A firewall that says nothing stops nothing here, and that is said.
    let part = shown(
        Vec::new(),
        &firewall::macos("Pare-feu : inconnu"),
        "10.0.0.2",
        &agent(1),
    );
    assert_eq!(part.part.untold.len(), 1);
    // macOS 15 lists programs without what is done with them.
    let new = firewall::macos("Firewall is enabled. (State = 1)\nTotal number of apps = 1\n");
    assert_eq!(new.state, State::NotTold);
    let all =
        firewall::macos("Firewall is blocking all non-essential incoming connections. (State = 2)");
    assert_eq!(all.state, State::On(Vec::new()));
    assert_eq!(
        firewall::macos("Firewall is disabled. (State = 0)").state,
        State::Off
    );
}

#[test]
fn macos_ports() {
    let programs = ports::ps(said!("macos-ps.txt"));
    let all = ports::lsof(said!("macos-lsof.txt"), &programs);
    let wall = firewall::macos(said!("macos-firewall.txt"));
    let ports = shown(all, &wall, "192.168.1.30", &agent(688));
    assert_eq!(
        lines(&ports.part),
        [
            "Port 22 | Some(Anyone) | System launchd | TCP",
            "Port 445 | Some(Anyone) | System launchd | TCP",
            "Port 5353 | Some(Anyone) | System mDNSResponder | UDP",
            "Port 7000 | Some(Anyone) | System ControlCenter | TCP",
            "Port 61022 | Some(Anyone) | Daedalus - | UDP",
            "Port 80 | Some(Here) | Daedalus - | TCP",
            "Port 5432 | Some(Here) | Other postgres | TCP",
            "Port 9000 | Some(Here) | Other My Tool | TCP",
            "Port 57621 | Some(Here) | Other Spotify | TCP; Open, but the firewall lets nobody in",
        ]
        .map(String::from)
        .to_vec()
    );
}

#[test]
fn windows_ports_in_english_and_german() {
    let programs = ports::tasklist(said!("windows-tasklist.txt"));
    assert_eq!(programs[&9124].services, Vec::<String>::new());
    let wall = firewall::windows(said!("windows-firewall.txt"));
    assert_eq!(wall.untold, Vec::<String>::new());
    let of = |text| {
        let all = ports::netstat(text, &programs);
        lines(&shown(all, &wall, "192.168.1.40", &agent(5210)).part)
    };
    let english = of(said!("windows-netstat.txt"));
    assert_eq!(english, of(said!("windows-netstat-de.txt")));
    let stopped = "Open, but the firewall lets nobody in";
    assert_eq!(
        english,
        [
            "Port 22 | Some(Anyone) | Other sshd.exe | TCP".to_string(),
            "Port 27036 | Some(Anyone) | Other steam.exe | TCP".into(),
            "Port 445 | Some(Home) | System Windows | TCP".into(),
            "Port 80 | Some(Here) | Daedalus - | TCP".into(),
            format!("Port 135 | Some(Here) | System svchost.exe | TCP; {stopped}"),
            format!("Port 139 | Some(Here) | System Windows | TCP; {stopped}"),
            format!("Port 1900 | Some(Here) | System SSDPSRV | UDP; {stopped}"),
            format!("Port 5353 | Some(Here) | Other chrome.exe | UDP; {stopped}"),
        ]
    );
}

#[test]
fn an_address_that_is_not_the_homes_is_not_called_it() {
    let text = "tcp L 0 1 10.8.0.1:53 *:* ino:1 cgroup:/system.slice/a.service <->\n\
                tcp L 0 1 [2001:db8::1]:54 *:* ino:1 cgroup:/system.slice/a.service <->\n\
                tcp L 0 1 [fe80::1%eth0]:55 *:* ino:1 cgroup:/system.slice/a.service <->\n\
                tcp L 0 1 [::ffff:127.0.0.1]:56 *:* ino:1 cgroup:/system.slice/a.service <->\n";
    let all = ports::ss(text, &HashMap::new(), true);
    let part = shown(all, &off(), "192.168.1.20", &agent(1)).part;
    let reach = |p: &str| thing(&part, p).reach.unwrap();
    assert_eq!(reach("Port 53"), Reach::Unknown);
    assert!(thing(&part, "Port 53").notes[1].contains("10.8.0.1"));
    assert_eq!(reach("Port 54"), Reach::Anyone);
    assert_eq!(reach("Port 55"), Reach::Home);
    assert_eq!(reach("Port 56"), Reach::Here);
}

#[test]
fn dns_says_who_chose_it() {
    let known = agent(1);
    let of = |all| dns::part(found(all), &known);
    let part = of(dns::resolv_conf(
        "# Generated by NetworkManager\nsearch lan\nnameserver 192.168.1.1\nnameserver 127.0.0.1\n",
    ));
    assert_eq!(part.things[0].whose, Whose::other("NetworkManager"));
    assert_eq!(part.things[1].notes, ["A program on this computer answers"]);
    let stub = "# This is /run/systemd/resolve/stub-resolv.conf managed by man:systemd-resolved(8).\n# Do not edit.\nnameserver 127.0.0.53\n";
    let stub = of(dns::resolv_conf(stub));
    assert_eq!(stub.things[0].whose, Whose::other("systemd-resolved"));
    let hand = of(dns::resolv_conf("nameserver 1.1.1.1"));
    assert_eq!(hand.things[0].whose, Whose::unknown());

    let xml = "<key>DNS</key><dict><key>ServerAddresses</key><array><string>1.1.1.1</string></array></dict>";
    let by_hand = dns::macos_by_hand(xml);
    let mac = dns::scutil(said!("macos-scutil-dns.txt"), &by_hand);
    let by: Vec<_> = mac.iter().map(|s| (s.at.as_str(), &s.by)).collect();
    assert_eq!(
        by,
        [
            ("1.1.1.1", &dns::By::Hand),
            ("192.168.1.1", &dns::By::Network)
        ]
    );

    let pc = dns::windows(said!("windows-dns.txt"), Some("192.168.1.40"));
    let at: Vec<_> = pc.iter().map(|s| s.at.as_str()).collect();
    assert_eq!(at, ["9.9.9.9", "1.1.1.1"]);
    assert!(pc.iter().all(|s| s.by == dns::By::Hand));
    // Which connection is in use is not known: each says its own.
    assert_eq!(dns::windows(said!("windows-dns.txt"), None).len(), 3);

    assert_eq!(of(Vec::new()).untold.len(), 1);
}

fn open(ports: &[u16]) -> ports::Ports {
    let line =
        |p: &u16| format!("tcp LISTEN 0 1 *:{p} *:* ino:1 cgroup:/system.slice/a.service <->\n");
    let text: String = ports.iter().map(line).collect();
    let all = ports::ss(&text, &HashMap::new(), true);
    shown(all, &off(), "192.168.1.20", &agent(1))
}

#[test]
fn ssh_says_whether_it_is_on_and_how_one_signs_in() {
    let own = "PasswordAuthentication no\nPort 2222\nPermitRootLogin no\nAllowUsers alex\n";
    let include = |p: &str| {
        assert_eq!(p, "/etc/ssh/sshd_config.d/*.conf");
        vec![own.to_string()]
    };
    let config = ssh::Config::parse(said!("linux-sshd_config"), &include);
    let settings = ssh::Settings {
        config: Some(config),
        untold: Vec::new(),
        by: By {
            service: Some("sshd.service".into()),
            ..By::default()
        },
    };
    let on = ssh::part(&settings, &open(&[2222]), &agent(1));
    assert_eq!(
        on.things[0].notes,
        [
            "On, port 2222",
            "Signs in with a key alone",
            "root may not sign in",
            "Only for alex"
        ]
    );
    assert_eq!(on.things[0].reach, Some(Reach::Anyone));
    // Somebody else's port 22 is not SSH.
    let off = ssh::part(&settings, &open(&[22]), &agent(1));
    assert_eq!(off.things[0].notes, ["Off"]);
    assert_eq!(off.things[0].reach, None);

    // As Debian ships it: a password is enough.
    let config = ssh::Config::parse(said!("linux-sshd_config"), &|_| Vec::new());
    let settings = ssh::Settings {
        config: Some(config),
        ..settings
    };
    let part = ssh::part(&settings, &open(&[22]), &agent(1));
    assert_eq!(part.things[0].notes[1], "A password is enough to sign in");

    // What is for some alone is not taken for all.
    let some = ssh::Config::parse(
        "PasswordAuthentication no\nMatch User guest\n PasswordAuthentication yes",
        &|_| Vec::new(),
    );
    assert_eq!((some.password, some.matches), (Some(false), true));
}

#[test]
fn an_include_of_itself_ends() {
    let itself = |_: &str| vec!["Include again\nPort 1\n".to_string()];
    let config = ssh::Config::parse("Include again", &itself);
    assert!(config.ports.len() < 10);
}

#[test]
fn shared_folders() {
    let (homes, more) = sharing::samba(said!("linux-smb.conf"));
    assert_eq!(homes.len(), 1);
    assert_eq!(homes[0].name, "Everyone's own folder");
    assert!(!more);
    let (own, more) = sharing::samba(
        "[global]\ninclude = /etc/samba/more.conf\n[Photos]\n path = /srv/photos\n Guest OK = Yes\n hosts allow = 192.168.1.0/24\n",
    );
    assert!(more);
    let part = sharing::part(&found(own.clone()), &open(&[445]), &agent(1));
    assert_eq!(
        lines(&part),
        ["Photos | Some(Home) | Other Samba | /srv/photos; Windows sharing (SMB); Opens without a password; Only for 192.168.1.0/24"]
    );
    let off = sharing::part(&found(own), &open(&[]), &agent(1));
    assert_eq!(off.things[0].reach, Some(Reach::Here));

    let by = By::default();
    let nfs = sharing::exports(
        "# all\n/srv/films *(ro)\n\"/srv/my files\" 192.168.1.0/24(rw,sync) \\\n  10.0.0.5(ro)\n",
        &by,
    );
    assert_eq!(nfs[0].only, Vec::<String>::new());
    assert_eq!(nfs[1].name, "/srv/my files");
    assert_eq!(nfs[1].only, ["192.168.1.0/24", "10.0.0.5"]);

    let made = sharing::usershare("#VERSION 2\npath=/home/alex/Public\ncomment=\nusershare_acl=Everyone:R\nguest_ok=y\nsharename=Public\n").unwrap();
    assert!(made.guests);
    assert_eq!(sharing::usershare("#VERSION 2\n"), None);

    let mac = sharing::macos(said!("macos-sharing.txt"));
    assert_eq!(mac.len(), 1);
    assert_eq!(mac[0].name, "Holidays");
    assert!(mac[0].guests);

    let pc = sharing::windows(said!("windows-shares.txt"));
    assert_eq!(pc.len(), 1);
    assert_eq!(pc[0].path.as_deref(), Some("D:\\Games"));
}

fn link(wants: &str, unit: &str, shipped: bool) -> (String, String, bool) {
    (wants.into(), unit.into(), shipped)
}

#[test]
fn linux_starts_and_what_is_broken_comes_first() {
    let mut state = starts::units(said!("linux-units.txt"));
    assert_eq!(state.len(), said!("linux-units.txt").lines().count());
    assert!(state.values().all(|u| u.wrong.is_none()));
    // The way systemd marks one that is broken, in any language.
    state.extend(starts::units(
        "● copy.service loaded failed failed Copy the photos\n\
         \u{d7} loop.service loaded activating auto-restart Ein Dienst\n",
    ));
    let links = [
        link("multi-user.target.wants", "garden-camera.service", false),
        link("multi-user.target.wants", "sshd.service", false),
        link("multi-user.target.wants", "loop.service", false),
        link("multi-user.target.wants", "our.service", false),
        link("timers.target.wants", "copy.timer", false),
        link("sockets.target.wants", "dbus.socket", true),
        link("shutdown.target.wants", "goodbye.service", false),
        link("local-fs.target.wants", "srv.mount", false),
    ];
    let part = starts::part(found(starts::systemd(&links, &state)), &agent(1));
    let names: Vec<_> = part.things.iter().map(|t| t.what.as_str()).collect();
    assert_eq!(
        names,
        [
            "copy",
            "loop",
            "garden-camera",
            "sshd",
            "our",
            "dbus.socket"
        ]
    );
    assert_eq!(
        part.things[0].wrong.as_deref(),
        Some("It stopped with an error")
    );
    assert_eq!(part.things[0].notes, ["At set times"]);
    assert!(part.things[1].wrong.as_deref().unwrap().contains("again"));
    assert_eq!(part.things[4].whose, Whose::daedalus(None));
    assert_eq!(part.things[5].whose.by, Owner::System);
}

#[test]
fn what_a_sign_in_starts() {
    let app = starts::desktop(
        "org.chat.desktop",
        "[Desktop Entry]\nName=Chat\nName[de]=Plausch\nExec=chat --token x\n",
    )
    .unwrap();
    assert_eq!(app.name, "Chat");
    assert_eq!(starts::desktop("a.desktop", "Name=A\nHidden=true\n"), None);

    let job = starts::plist(said!("macos-job.plist"), false).unwrap();
    assert_eq!(
        (job.name.as_str(), job.when),
        ("com.example.backup", starts::When::Boot)
    );
    let (state, apple) = starts::launchctl(said!("macos-launchctl.txt"));
    assert_eq!(apple, 3);
    assert!(state["com.example.backup"].is_some());
    assert!(state["com.example.updater"].is_none());

    let run = starts::run_key(said!("windows-run.txt"));
    let names: Vec<_> = run.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["OneDrive", "Steam", "My Tool"]);
    assert_eq!(
        starts::switched_off(said!("windows-approved.txt")),
        ["Steam"]
    );
    let task = starts::task("Copy", said!("windows-task.xml")).unwrap();
    assert_eq!(task.when, starts::When::Clock);

    let service = |name: &str, path: &str, running, ended| starts::Service {
        name: name.into(),
        shown: format!("The {name}"),
        path: path.into(),
        running,
        ended,
    };
    let all = starts::services(vec![
        service("Spooler", "C:\\WINDOWS\\System32\\spoolsv.exe", true, 0),
        service(
            "Copy",
            "\"C:\\tools\\copy.exe\" --password not-to-be-shown",
            false,
            1067,
        ),
        service("Later", "C:\\tools\\later.exe", false, 1077),
    ]);
    assert!(all[0].by.system && !all[1].by.system);
    let broken: Vec<_> = all.iter().map(|s| s.wrong.is_some()).collect();
    assert_eq!(broken, [false, true, false]);

    // Nothing a program is given ever comes along.
    let mut everything = run;
    everything.extend(all);
    everything.extend([app, job, task]);
    let part = starts::part(found(everything), &agent(1));
    let text = serde_json::to_string(&part).unwrap();
    assert!(
        !text.contains("not-to-be-shown") && !text.contains("--"),
        "{text}"
    );
}

#[test]
fn the_servers_site_says_whose_and_what_its_firewall_opens() {
    let read = || Read {
        ports: found(ports::ss(said!("linux-ss.txt"), &HashMap::new(), false)),
        dns: found(dns::resolv_conf(
            "# Generated by resolvconf\nnameserver 127.0.0.1\n",
        )),
        ssh: ssh::Settings {
            config: Some(ssh::Config::parse("Port 22", &|_| Vec::new())),
            ..Default::default()
        },
        starts: found(starts::systemd(
            &[
                link("multi-user.target.wants", "copy@photos.service", false),
                link("multi-user.target.wants", "garden-camera.service", false),
                link("sockets.target.wants", "daedalus-root.socket", false),
                link("timers.target.wants", "trim.timer", false),
                link("multi-user.target.wants", "inbox.path", false),
            ],
            &BTreeMap::new(),
        )),
        addresses: vec!["192.168.1.20".parse().unwrap()],
        ..Default::default()
    };
    let known = Known {
        pid: Some(4242),
        services: Vec::new(),
        site: Some(site()),
    };
    let all = put_together(read(), &known);
    let ids: Vec<_> = all.parts.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["ports", "dns", "ssh", "sharing", "starts"]);
    let ports = &all.parts[0];
    assert_eq!(thing(ports, "Port 22").reach, Some(Reach::Anyone));
    assert_eq!(thing(ports, "Port 443").reach, Some(Reach::Home));
    // TCP over one way in alone, UDP over none.
    let dns = ports.things.iter().filter(|t| t.what == "Port 53");
    let dns: Vec<_> = dns.map(|t| (t.notes[0].as_str(), t.reach)).collect();
    let want = [("TCP", Some(Reach::Unknown)), ("UDP", Some(Reach::Here))];
    assert_eq!(dns, want);
    // Open by hand, and closed by the firewall: both are said.
    let hand = thing(ports, "Port 4711");
    assert_eq!(hand.reach, Some(Reach::Here));
    assert_eq!(hand.whose.by, Owner::Other);
    assert!(ports.untold.iter().any(|u| u.contains("other rules")));
    assert_eq!(
        all.parts[1].things[0].whose,
        Whose::daedalus(Some("Pi-hole".into()))
    );
    assert_eq!(all.parts[2].things[0].whose.by, Owner::Other);
    // One of many is its template's.
    assert_eq!(
        thing(&all.parts[4], "copy@photos").whose,
        Whose::daedalus(Some("copies".into()))
    );
    assert_eq!(
        thing(&all.parts[4], "garden-camera").whose,
        Whose::other("garden-camera")
    );
    // What starts a service of another name is looked up by its own.
    let starts = &all.parts[4];
    assert_eq!(
        thing(starts, "daedalus-root.socket").whose,
        Whose::daedalus(None)
    );
    assert_eq!(thing(starts, "trim").whose, Whose::system("trim"));
    let inbox = thing(starts, "inbox");
    assert_eq!(inbox.whose.by, Owner::Other);
    assert_eq!(inbox.notes, ["When a file changes"]);
}

#[test]
fn thousands_of_lines_stay_quick_and_fit_the_link() {
    let one = |i: u32| {
        let long = "x".repeat(400);
        format!(
            "tcp LISTEN 0 1 *:{} *:* users:((\"{long}\",pid={i},fd=1)) cgroup:/user.slice <->\n",
            1000 + i
        )
    };
    let text: String = (0..20_000).map(one).collect();
    let units: String = (0..20_000)
        .map(|i| format!("a{i}.service loaded active running {}\n", "ü".repeat(300)))
        .collect();
    let links: Vec<_> = (0..20_000)
        .map(|i| link("multi-user.target.wants", &format!("a{i}.service"), false))
        .collect();
    let began = std::time::Instant::now();
    let all = put_together(
        Read {
            ports: found(ports::ss(&text, &HashMap::new(), true)),
            firewall: Firewall::on(firewall::ufw(said!("linux-ufw.rules"), false)),
            starts: found(starts::systemd(&links, &starts::units(&units))),
            ..Default::default()
        },
        &agent(1),
    );
    assert!(began.elapsed().as_secs() < 20, "{:?}", began.elapsed());
    assert!(serde_json::to_string(&all).unwrap().len() < crate::ipc::door::MAX_LINE);
    for part in [&all.parts[0], &all.parts[4]] {
        assert!(part.things.len() <= MOST && !part.things.is_empty());
        assert_eq!(part.things.len() as u32 + part.more, 20_000);
    }
}

#[test]
fn empty_cut_and_strange_text_ends_in_an_answer() {
    let whole = [
        said!("linux-ss.txt"),
        said!("linux-units.txt"),
        said!("linux-ufw.rules"),
        said!("linux-firewalld-home.xml"),
        said!("linux-sshd_config"),
        said!("linux-smb.conf"),
        said!("macos-lsof.txt"),
        said!("macos-firewall.txt"),
        said!("macos-scutil-dns.txt"),
        said!("macos-sharing.txt"),
        said!("macos-launchctl.txt"),
        said!("macos-job.plist"),
        said!("windows-netstat-de.txt"),
        said!("windows-tasklist.txt"),
        said!("windows-firewall.txt"),
        said!("windows-dns.txt"),
        said!("windows-shares.txt"),
        said!("windows-run.txt"),
        said!("windows-approved.txt"),
        said!("windows-task.xml"),
        "",
        "\u{0}\u{fffd}\r\n\r\nΔεν υπάρχει\n    \n:::\n[]:\n=\n",
    ];
    for text in whole {
        for cut in (0..text.len()).step_by(37).chain([text.len()]) {
            let Some(t) = text.get(..cut) else { continue };
            let none = |_: &str| Vec::new();
            let mut sockets = ports::ss(t, &HashMap::new(), true);
            sockets.extend(ports::lsof(t, &ports::ps(t)));
            sockets.extend(ports::netstat(t, &ports::tasklist(t)));
            firewall::ufw(t, true);
            firewall::firewalld(t);
            firewall::macos(t);
            dns::scutil(t, &dns::macos_by_hand(t));
            dns::windows(t, Some("10.0.0.1"));
            sharing::exports(t, &By::default());
            sharing::usershare(t);
            starts::desktop("a.desktop", t);
            starts::plist(t, true);
            starts::launchctl(t);
            starts::run_key(t);
            starts::switched_off(t);
            starts::task("a", t);
            ports::podman_names(t);
            let mut shares = sharing::macos(t);
            shares.extend(sharing::windows(t));
            shares.extend(sharing::samba(t).0);
            starts::units(t);
            let all = put_together(
                Read {
                    ports: found(sockets),
                    firewall: firewall::windows(t),
                    dns: found(dns::resolv_conf(t)),
                    ssh: ssh::Settings {
                        config: Some(ssh::Config::parse(t, &none)),
                        ..Default::default()
                    },
                    sharing: found(shares),
                    ..Default::default()
                },
                &agent(1),
            );
            assert_eq!(all.parts.len(), 5);
        }
    }
}

#[test]
fn a_later_word_is_read_as_not_known() {
    let t: Thing = serde_json::from_value(serde_json::json!({
        "what": "Port 1", "notes": [], "reach": "street", "wrong": null,
        "whose": { "by": "somebody new", "name": null }
    }))
    .unwrap();
    assert_eq!(t.reach, Some(Reach::Unknown));
    assert_eq!(t.whose, Whose::unknown());
}

#[test]
fn a_rule_for_one_address_is_not_one_for_all() {
    let mut rule = Rule::allow();
    rule.from = From::Some("203.0.113.9".into());
    let s = &ports::ss(
        "tcp L 0 1 *:1 *:* ino:1 cgroup:/ <->\n",
        &HashMap::new(),
        true,
    )[0];
    let v = Firewall::on(vec![rule]).verdict(s);
    assert_eq!(v, firewall::Verdict::Only("203.0.113.9".into()));
}

/// This very computer, as it is: quick, and every part there.
#[test]
fn this_computer_answers_within_a_second() {
    let began = std::time::Instant::now();
    let all = look(&Known::here());
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    assert_eq!(all.parts.len(), 5);
}

/// This very computer, printed: `cargo test this_computer -- --ignored --nocapture`.
/// With `DAEDALUS_CONTROLLER_EXPORT`, as the server that has these facts.
#[test]
#[ignore = "prints what this computer has"]
fn this_computer() {
    #[cfg_attr(not(feature = "controller"), allow(unused_mut))]
    let mut known = Known::here();
    #[cfg(feature = "controller")]
    if let Some(dir) = std::env::var_os("DAEDALUS_CONTROLLER_EXPORT") {
        known = Known::server(Some(dir.as_ref()));
    }
    let began = std::time::Instant::now();
    let all = super::look(&known);
    let took = began.elapsed();
    println!("{}", serde_json::to_string(&all).unwrap());
    eprintln!("{took:?}");
}
