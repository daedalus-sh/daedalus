//! The services reader's one writing door: Pocket ID's admin API for one
//! account, the Profile page's (`app/src/core/settings/profile.ts`, which
//! called it with the app's own copy of the key). The controller names the
//! account by the id its people store links to the signed-in person; the
//! reader holds the key, dials `pocket-id:1411` and sends the fixed request
//! for the operation, nothing the controller could widen: a fixed method
//! and path per operation, the account id checked again here, and the
//! credential header alone.
//!
//! A request is the 16-byte frame `ACC\n<operation>`, a big-endian `u32`
//! length and that many bytes: the account id, then for a save `\n` and the
//! JSON body, for a picture `\n`, its content type, `\n` and its bytes.
//! The reply is one byte, then for an answer the status (`u16`) and the
//! body (`u32` length, then the bytes, at most [`BODY`]; for the picture
//! read, at most [`PICTURE`], and the body is Pocket ID's content type,
//! `\n`, then the image's bytes).
//!
//! Attempts are the app's (`pocket()` in profile.ts): a read is tried on a
//! rising budget, 1 s, 2.5 s then 10 s, again only when no answer came; a
//! write gets one 10 s attempt, never replayed, since a second PUT can undo
//! a change made meanwhile.

/// What a request asks of Pocket ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// `GET /api/admin/users/<id>`.
    Get,
    /// `PUT /api/admin/users/<id>`, the JSON body as given.
    Save,
    /// `PUT /api/admin/users/<id>/profile-picture`, as a multipart form.
    PictureSave,
    /// `DELETE /api/admin/users/<id>/profile-picture`.
    PictureReset,
    /// `GET /api/users/<id>/profile-picture.png`: the picture itself, for
    /// `/api/profile-picture`.
    Picture,
}

pub const OPS: [Op; 5] = [
    Op::Get,
    Op::Save,
    Op::PictureSave,
    Op::PictureReset,
    Op::Picture,
];

/// A request's payload, at most: a 5 MB picture and its id and type.
pub const REQUEST: usize = 5 * 1024 * 1024 + 1024;
/// An answer's body, at most: an account or a problem document.
pub const BODY: usize = 256 * 1024;
/// The picture read's body, at most: a picture Pocket ID was given (5 MB
/// at most, as an upload here) and its content type.
pub const PICTURE: usize = 5 * 1024 * 1024 + 1024;
/// The reply, at most.
pub const REPLY: usize = 1 + 2 + 4 + BODY;

/// The attempts, in milliseconds.
pub const READ_LADDER: [u64; 3] = [1_000, 2_500, 10_000];
pub const WRITE_ONCE: [u64; 1] = [10_000];

/// The picture types Pocket ID accepts (`PICTURE_TYPES`).
pub const PICTURE_TYPES: [&str; 2] = ["image/png", "image/jpeg"];

impl Op {
    pub fn frame(self) -> [u8; 16] {
        let mut frame = *b"ACC\n\0\0\0\0\0\0\0\0\0\0\0\0";
        let name: &[u8] = match self {
            Self::Get => b"get",
            Self::Save => b"save",
            Self::PictureSave => b"pic-save",
            Self::PictureReset => b"pic-reset",
            Self::Picture => b"pic-get",
        };
        frame[4..4 + name.len()].copy_from_slice(name);
        frame
    }
    pub fn decode(frame: [u8; 16]) -> Option<Self> {
        OPS.into_iter().find(|op| op.frame() == frame)
    }
    pub fn method(self) -> &'static str {
        match self {
            Self::Get | Self::Picture => "GET",
            Self::Save | Self::PictureSave => "PUT",
            Self::PictureReset => "DELETE",
        }
    }
    pub fn path(self, id: &str) -> String {
        match self {
            Self::Get | Self::Save => format!("/api/admin/users/{id}"),
            Self::PictureSave | Self::PictureReset => {
                format!("/api/admin/users/{id}/profile-picture")
            }
            Self::Picture => format!("/api/users/{id}/profile-picture.png"),
        }
    }
    pub fn reading(self) -> bool {
        matches!(self, Self::Get | Self::Picture)
    }
    /// The most an answer's body may hold.
    pub fn body_cap(self) -> usize {
        if self == Self::Picture {
            PICTURE
        } else {
            BODY
        }
    }
    /// The most a reply may hold.
    pub fn reply_cap(self) -> usize {
        1 + 2 + 4 + self.body_cap()
    }
    pub fn attempts(self) -> &'static [u64] {
        if self.reading() {
            &READ_LADDER
        } else {
            &WRITE_ONCE
        }
    }
}

/// A Pocket ID account id as the people store keeps it: 1 to 64 letters,
/// digits or dashes, a URL path segment as it stands.
pub fn valid_id(s: &str) -> bool {
    (1..=64).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

/// A request, whole, as the reader takes it apart.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub op: Op,
    pub id: String,
    /// A save's JSON body, a picture's bytes; empty otherwise.
    pub body: Vec<u8>,
    /// A picture's content type.
    pub content_type: Option<&'static str>,
}

impl Request {
    /// The bytes after the frame: the length, then the payload.
    pub fn encode(&self) -> Option<Vec<u8>> {
        if !valid_id(&self.id) {
            return None;
        }
        let mut payload = self.id.as_bytes().to_vec();
        match (self.op, self.content_type) {
            (Op::Save, None) => {
                payload.push(b'\n');
                payload.extend_from_slice(&self.body);
            }
            (Op::PictureSave, Some(t)) => {
                payload.push(b'\n');
                payload.extend_from_slice(t.as_bytes());
                payload.push(b'\n');
                payload.extend_from_slice(&self.body);
            }
            (Op::Get | Op::PictureReset | Op::Picture, None) if self.body.is_empty() => {}
            _ => return None,
        }
        if payload.len() > REQUEST {
            return None;
        }
        let mut out = (payload.len() as u32).to_be_bytes().to_vec();
        out.extend(payload);
        Some(out)
    }

    /// The payload (without its length) for `op`, or None when it is not
    /// one this door sends.
    pub fn decode(op: Op, payload: &[u8]) -> Option<Self> {
        if payload.len() > REQUEST {
            return None;
        }
        let (id, rest) = match payload.iter().position(|b| *b == b'\n') {
            Some(at) => (&payload[..at], Some(&payload[at + 1..])),
            None => (payload, None),
        };
        let id = std::str::from_utf8(id).ok().filter(|s| valid_id(s))?;
        let (body, content_type) = match (op, rest) {
            (Op::Get | Op::PictureReset | Op::Picture, None) => (Vec::new(), None),
            (Op::Save, Some(json)) => {
                serde_json::from_slice::<serde_json::Value>(json)
                    .ok()
                    .filter(serde_json::Value::is_object)?;
                (json.to_vec(), None)
            }
            (Op::PictureSave, Some(rest)) => {
                let at = rest.iter().position(|b| *b == b'\n')?;
                let kind = std::str::from_utf8(&rest[..at]).ok()?;
                let kind = PICTURE_TYPES.into_iter().find(|t| *t == kind)?;
                let bytes = &rest[at + 1..];
                if bytes.is_empty() {
                    return None;
                }
                (bytes.to_vec(), Some(kind))
            }
            _ => return None,
        };
        Some(Self {
            op,
            id: id.to_owned(),
            body,
            content_type,
        })
    }
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Pocket ID answered: its status and body.
    Answered { status: u16, body: Vec<u8> },
    /// No answer in any attempt (refused, cut off, timed out).
    Silent,
    /// The reader holds no Pocket ID key.
    NoKey,
}

impl Reply {
    pub fn encode(&self) -> Vec<u8> {
        self.encode_capped(BODY)
    }
    /// The reply to `op`, whose body may hold [`Op::body_cap`].
    pub fn encode_for(&self, op: Op) -> Vec<u8> {
        self.encode_capped(op.body_cap())
    }
    fn encode_capped(&self, cap: usize) -> Vec<u8> {
        match self {
            Self::Answered { status, body } if body.len() <= cap => {
                let mut out = vec![0];
                out.extend_from_slice(&status.to_be_bytes());
                out.extend_from_slice(&(body.len() as u32).to_be_bytes());
                out.extend_from_slice(body);
                out
            }
            // An answer over the cap is no answer the app could read.
            Self::Answered { .. } | Self::Silent => vec![1],
            Self::NoKey => vec![2],
        }
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        Self::decode_capped(bytes, BODY)
    }
    /// The reply to `op`, whose body may hold [`Op::body_cap`].
    pub fn decode_for(op: Op, bytes: &[u8]) -> Option<Self> {
        Self::decode_capped(bytes, op.body_cap())
    }
    fn decode_capped(bytes: &[u8], cap: usize) -> Option<Self> {
        match bytes.first()? {
            0 => {
                let status = u16::from_be_bytes(bytes.get(1..3)?.try_into().ok()?);
                let len = u32::from_be_bytes(bytes.get(3..7)?.try_into().ok()?) as usize;
                let body = bytes.get(7..)?;
                (len <= cap && body.len() == len).then(|| Self::Answered {
                    status,
                    body: body.to_vec(),
                })
            }
            1 if bytes.len() == 1 => Some(Self::Silent),
            2 if bytes.len() == 1 => Some(Self::NoKey),
            _ => None,
        }
    }
}

/// The form a picture goes up in, as `FormData` with one `file` field
/// named the way the app named it: its content type and body.
pub fn picture_form(content_type: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    let name = if content_type == "image/png" {
        "picture.png"
    } else {
        "picture.jpg"
    };
    // A boundary the bytes do not hold: a counter until one is found.
    let mut n: u64 = 0;
    let boundary = loop {
        let b = format!("----daedalus-profile-picture-{n:016x}");
        if !bytes.windows(b.len()).any(|w| w == b.as_bytes()) {
            break b;
        }
        n += 1;
    };
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: {content_type}\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "3f1c2b9e-0d4a-4c8e-9b1f-6a7d5e2c4b10";

    #[test]
    fn frames_are_distinct_and_never_a_read() {
        for op in OPS {
            assert_eq!(Op::decode(op.frame()), Some(op));
            assert_eq!(super::super::Read::decode(op.frame()), None);
            assert!(op.path(ID).starts_with("/api/"));
            assert_eq!(op.reading(), op.method() == "GET");
        }
        assert_eq!(
            Op::Picture.path(ID),
            format!("/api/users/{ID}/profile-picture.png")
        );
        assert_eq!(Op::Picture.attempts(), &READ_LADDER);
        assert_eq!(Op::Get.attempts(), &READ_LADDER);
        assert_eq!(Op::PictureSave.attempts(), &WRITE_ONCE);
    }

    #[test]
    fn requests_round_trip_and_refuse_anything_else() {
        let cases = [
            Request {
                op: Op::Get,
                id: ID.into(),
                body: vec![],
                content_type: None,
            },
            Request {
                op: Op::Save,
                id: ID.into(),
                body: br#"{"username":"ana"}"#.to_vec(),
                content_type: None,
            },
            Request {
                op: Op::PictureSave,
                id: ID.into(),
                body: b"\x89PNG\n\nbytes".to_vec(),
                content_type: Some("image/png"),
            },
            Request {
                op: Op::PictureReset,
                id: ID.into(),
                body: vec![],
                content_type: None,
            },
        ];
        for r in cases {
            let wire = r.encode().unwrap();
            assert_eq!(
                u32::from_be_bytes(wire[..4].try_into().unwrap()) as usize,
                wire.len() - 4
            );
            assert_eq!(Request::decode(r.op, &wire[4..]), Some(r));
        }
        for (op, payload) in [
            (Op::Get, b"../x".as_slice()),
            (Op::Get, b"a/b"),
            (Op::Get, b""),
            (Op::Get, b"id\nextra"),
            (Op::Save, b"id"),
            (Op::Save, b"id\n[1]"),
            (Op::Save, b"id\nnot json"),
            (Op::PictureSave, b"id\nimage/gif\nGIF89a"),
            (Op::PictureSave, b"id\nimage/png\n"),
        ] {
            assert_eq!(Request::decode(op, payload), None, "{op:?}");
        }
    }

    #[test]
    fn replies_round_trip() {
        for r in [
            Reply::Answered {
                status: 200,
                body: b"{}".to_vec(),
            },
            Reply::Silent,
            Reply::NoKey,
        ] {
            assert_eq!(Reply::decode(&r.encode()), Some(r));
        }
        let over = Reply::Answered {
            status: 200,
            body: vec![b' '; BODY + 1],
        };
        assert_eq!(Reply::decode(&over.encode()), Some(Reply::Silent));
        assert_eq!(Reply::decode(&[0, 0]), None);
        // The picture read alone may carry a picture's size.
        assert_eq!(
            Reply::decode_for(Op::Picture, &over.encode_for(Op::Picture)),
            Some(over.clone())
        );
        assert_eq!(Reply::decode(&over.encode_for(Op::Picture)), None);
        let picture = Reply::Answered {
            status: 200,
            body: vec![b' '; PICTURE + 1],
        };
        assert_eq!(picture.encode_for(Op::Picture), vec![1]);
        assert_eq!(Op::Picture.reply_cap(), 7 + PICTURE);
        assert_eq!(Op::Get.reply_cap(), REPLY);
    }

    #[test]
    fn a_picture_goes_up_as_one_file_field() {
        let (kind, body) = picture_form("image/jpeg", b"JPEGBYTES");
        let boundary = kind.strip_prefix("multipart/form-data; boundary=").unwrap();
        let text = String::from_utf8(body).unwrap();
        assert!(text.starts_with(&format!("--{boundary}\r\n")));
        assert!(text.contains("name=\"file\"; filename=\"picture.jpg\"\r\nContent-Type: image/jpeg\r\n\r\nJPEGBYTES\r\n"));
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
        // A boundary inside the picture is never the one used.
        let tricky = b"----daedalus-profile-picture-0000000000000000".to_vec();
        let (kind, _) = picture_form("image/png", &tricky);
        assert!(kind.ends_with("0000000000000001"));
    }
}
