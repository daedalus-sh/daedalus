use super::*;

fn mac() -> Mac {
    Mac {
        apple_silicon: true,
        virtualization: true,
        macos: "27.2.1".into(),
        memory: 16 * GB,
        free: 100 * GB,
        again: false,
    }
}

#[test]
fn a_mac_that_cannot_says_why_in_one_sentence() {
    assert_eq!(judge(&mac()), Ok(()));
    let no = |m: Mac| judge(&m).unwrap_err();
    let cases = [
        (
            no(Mac {
                apple_silicon: false,
                ..mac()
            }),
            "Apps need a Mac with Apple silicon, and this one has an Intel processor.",
        ),
        (
            no(Mac {
                macos: "15.7.2".into(),
                ..mac()
            }),
            "Update macOS to run apps here: they need macOS 26, and this Mac has 15.7.2.",
        ),
        (
            no(Mac {
                virtualization: false,
                ..mac()
            }),
            "This Mac cannot run apps, because macOS does not let it run a small Linux.",
        ),
        (
            no(Mac {
                memory: 4 * GB,
                ..mac()
            }),
            "Apps need a Mac with 8 GB of memory, and this one has 4 GB.",
        ),
        (
            no(Mac {
                free: 18 * GB,
                ..mac()
            }),
            "Apps need 20 GB of free disk, and this Mac has 18 GB.",
        ),
    ];
    for (said, want) in cases {
        assert_eq!(said, want);
    }
    // With the apps' data here already, less will do.
    let again = Mac {
        free: 18 * GB,
        again: true,
        ..mac()
    };
    assert_eq!(judge(&again), Ok(()));
}

#[test]
fn the_memory_is_modest() {
    for (mac, linux) in [(8, 2), (12, 3), (16, 4), (48, 4), (512, 4)] {
        assert_eq!(memory_mb(mac * GB), linux * 1024, "{mac} GB");
    }
}

#[test]
fn a_new_image_that_does_not_come_up_goes_back_and_is_not_tried_again() {
    let mut i = Images::default();
    assert!(i.take("one"));
    // The first has nothing before it.
    assert!(!i.back());
    i.works = true;
    assert!(!i.take("one"));

    assert!(i.take("two"));
    assert_eq!(i.previous.as_deref(), Some("one"));
    assert!(i.back());
    assert_eq!(i.current.as_deref(), Some("one"));
    assert!(!i.take("two"), "refused for good");

    // A third is another try, and one that never worked is not kept for it.
    assert!(i.take("three") && !i.works);
    assert!(i.take("four"));
    assert_eq!(i.previous.as_deref(), Some("one"));
    i.works = true;
    assert!(!i.back(), "one that worked is not left for a passing fault");
    // An older agent names the one before, which is still here.
    assert!(i.take("one"));
    assert_eq!(i.previous.as_deref(), Some("four"));
}

#[test]
fn the_pin_is_read_and_is_of_this_protocol() {
    let p: Pin = serde_json::from_str(PIN).unwrap();
    assert_eq!(p.protocol, PROTOCOL, "make a new image and pin it");
    assert_eq!(p.sha256.len(), 64);
}

/// helper.swift and this agree on what neither can import from the other.
#[test]
fn the_helper_says_the_same() {
    use crate::node::containers::calls::{CALLS, DOOR};
    let swift = include_str!("../../../macos/linux/helper.swift");
    for line in [
        format!("let revision = {REVISION}\n"),
        format!("let folderPlaces = {PLACES}\n"),
        format!("let callsPort: UInt32 = {CALLS}\n"),
        format!("let doorPort: UInt32 = {DOOR}\n"),
        "\"{\\\"time\\\":{\\\"ms\\\":\\(now)}}\"".into(),
        "\"\\\"stop\\\"\"".into(),
    ] {
        assert!(swift.contains(&line), "{line}");
    }
    let said = |c: &Call| serde_json::to_string(c).unwrap();
    assert_eq!(said(&Call::Time { ms: 5 }), r#"{"time":{"ms":5}}"#);
    assert_eq!(said(&Call::Stop), r#""stop""#);
}

/// A pinned download from a server of its own on this Mac.
fn served(body: Vec<u8>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/linux.tar.xz", l.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut c, _) = l.accept().unwrap();
        let _ = c.read(&mut [0; 4096]);
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
        let _ = c.write_all(head.as_bytes());
        let _ = c.write_all(&body);
    });
    url
}

#[test]
fn only_the_pinned_image_is_kept() {
    let dir = std::env::temp_dir().join(format!("daedalus-linux-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (src, images) = (dir.join("src"), dir.join("images"));
    std::fs::create_dir_all(&src).unwrap();
    for f in ["kernel", "initrd", "root.img"] {
        std::fs::write(src.join(f), f).unwrap();
    }
    let mut tar = Command::new("/usr/bin/tar");
    tar.arg("-cJf").arg(dir.join("t")).arg("-C").arg(&src);
    tar.args(["kernel", "initrd", "root.img"]);
    exec::stdout_or(tar, QUICK, Text::Lossy).unwrap();
    let body = std::fs::read(dir.join("t")).unwrap();
    let (size, sha256) = hash(&mut &body[..], std::io::sink(), &|| false).unwrap();
    let pin = |body: &[u8]| Pin {
        url: Some(served(body.to_vec())),
        sha256: sha256.clone(),
        size,
        unpacked: 1,
        protocol: PROTOCOL,
    };

    let mut other = body.clone();
    other[40] ^= 1;
    let mut longer = body.clone();
    longer.push(0);
    for bad in [&other[..], &longer, &body[..body.len() - 1]] {
        assert!(fetch(&pin(bad), &images, &|| false).is_err());
        assert!(!images.join(&sha256).exists());
    }
    // Switched off while it comes: given up, and nothing of it is kept.
    let off = fetch(&pin(&body), &images, &|| true).unwrap_err();
    assert!(off.contains("given up"), "{off}");
    assert!(!images.join(&sha256).exists());
    fetch(&pin(&body), &images, &|| false).unwrap();
    let kept = std::fs::read_to_string(images.join(&sha256).join("root.img")).unwrap();
    assert_eq!(kept, "root.img");
    assert!(!images.join("new").exists());

    let unpublished = Pin {
        url: None,
        ..pin(&body)
    };
    assert!(fetch(&unpublished, &images, &|| false)
        .unwrap_err()
        .contains("no Linux for apps yet"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_call_is_a_line_each_way_and_is_given_up_when_told() {
    let never = || false;
    let answer = |with: &'static [u8]| {
        let (a, mut b) = UnixStream::pair().unwrap();
        std::thread::spawn(move || {
            let mut line = String::new();
            BufReader::new(b.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            assert_eq!(line, "{\"host_id\":5}\n");
            b.write_all(with).unwrap();
        });
        ask::<u32>(a, &Call::HostId(5), QUICK, &never)
    };
    assert_eq!(answer(b"{\"Ok\":100004}\n"), Ok(100_004));
    assert_eq!(answer(b"{\"Err\":\"no\"}\n"), Err(Off::Said("no".into())));
    // Cut in the middle: whether it was done is not known, so not `NotThere`.
    let cut = answer(b"{\"Ok\":1");
    assert!(matches!(cut, Err(Off::Said(why)) if why.contains("went away")));

    let (a, _held) = UnixStream::pair().unwrap();
    let told = ask::<u32>(a, &Call::HostId(5), QUICK, &|| true);
    assert_eq!(told, Err(Off::Said("stopped".into())));
}

#[test]
fn a_folder_keeps_its_place_while_others_come_and_go() {
    let set = |f: &[&str]| f.iter().map(|f| f.to_string()).collect::<BTreeSet<_>>();
    let one = at_places(&BTreeMap::new(), &set(&["/b", "/c"])).unwrap();
    assert_eq!((&*one["folder0"], &*one["folder1"]), ("/b", "/c"));
    let two = at_places(&one, &set(&["/a", "/c"])).unwrap();
    assert_eq!((&*two["folder0"], &*two["folder1"]), ("/a", "/c"));
    let many: BTreeSet<String> = (0..=PLACES).map(|n| format!("/{n}")).collect();
    assert!(at_places(&two, &many).is_err());
}

/// Switched off while another image is named: the one here removes the apps.
#[test]
fn to_remove_the_apps_no_other_image_is_brought() {
    let dir = std::env::temp_dir().join(format!("daedalus-leaving-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("images/old")).unwrap();
    let linux = Linux { dir: dir.clone() };
    let kept = Images {
        current: Some("old".into()),
        works: true,
        ..Images::default()
    };
    linux.write("image.json", &kept).unwrap();
    let asked = std::cell::Cell::new(false);
    let stopping = || {
        asked.set(true);
        true
    };
    assert_eq!(linux.image(true, &stopping), Ok(kept));
    assert!(!asked.get(), "a download was begun");
    std::fs::remove_dir_all(&dir).unwrap();
}
