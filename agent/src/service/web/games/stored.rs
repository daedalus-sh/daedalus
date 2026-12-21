//! 6.3.5: a League frame's stored size, computed when the game loop writes
//! it. Postgres's `pg_column_size(body)` was what `league.match` reports as
//! each key's `bytes`; the mirror used to ask Postgres for it after sending a
//! frame (`frame_bytes`). Replication stopped in 6.3.5 and the app's table
//! went in 6.3.6, so the controller works it out the way Postgres stored the
//! row, and the figure stays the one the page has always shown:
//!
//! - the body's `jsonb` binary form (src/backend/utils/adt/jsonb_util.c
//!   `convertToJsonb`): a container header, one JEntry per element (an
//!   object's keys first, shortest first, then their values), strings as
//!   UTF-8, numbers as `numeric` varlenas aligned to four bytes;
//! - the row as `heap_form_tuple` lays out `league_frames`' eight columns
//!   (a short varlena header for a value under 127 bytes);
//! - TOAST (heaptoast.c `heap_toast_insert_or_update`) when the row passes
//!   2032 bytes: the largest extended column compressed with lz4 (the
//!   cluster's `default_toast_compression`), kept only when it saves more
//!   than two bytes, and moved out of line while it is still too large.
//!
//! The lz4 is the reference library's `LZ4_compress_default` (lz4.c,
//! 1.10.0, the version the cluster links), replayed here for its length
//! alone. Checked against every frame Postgres held on 2026-12-19: 6,110
//! bodies, 677 of them compressed, all equal. When a frame does reach
//! Postgres again (the way back), the size Postgres reports replaces this
//! one (store history/own.rs `frame_bytes`).
use super::super::reports::{number, J};
use super::jsonb::numeric;

/// `pg_column_size(body)` of a `league_frames` row image; None without a
/// body (SQL NULL).
pub(super) fn frame_body_size(row: &J) -> Option<f64> {
    let J::Obj(fields) = row else { return None };
    let get = |k: &str| {
        let key: Vec<u16> = k.encode_utf16().collect();
        fields.iter().rev().find(|(f, _)| *f == key).map(|(_, v)| v)
    };
    let body = match get("body") {
        None | Some(J::Null) => return None,
        Some(b) => b,
    };
    let text = |k: &str| match get(k) {
        Some(J::Str(s)) => Some(String::from_utf16_lossy(s).len()),
        _ => None,
    };
    let payload = jsonb(&V::from(body));
    let game_time = !matches!(get("game_time"), None | Some(J::Null));
    Some(stored(&payload, text("kind")?, text("key")?, game_time) as f64)
}

// ── jsonb's binary form ──────────────────────────────────────────────────

const JENTRY_OFFLENMASK: u32 = 0x0FFF_FFFF;
const JENTRY_HAS_OFF: u32 = 0x8000_0000;
const JENTRY_TYPEMASK: u32 = 0x7000_0000;
const JENTRY_ISNUMERIC: u32 = 0x1000_0000;
const JENTRY_ISBOOL_FALSE: u32 = 0x2000_0000;
const JENTRY_ISBOOL_TRUE: u32 = 0x3000_0000;
const JENTRY_ISNULL: u32 = 0x4000_0000;
const JENTRY_ISCONTAINER: u32 = 0x5000_0000;
const JB_FSCALAR: u32 = 0x1000_0000;
const JB_FOBJECT: u32 = 0x2000_0000;
const JB_FARRAY: u32 = 0x4000_0000;
const JB_OFFSET_STRIDE: usize = 32;

/// A JSON value as `jsonb_in` reads it: numbers by their decimal text.
pub(super) enum V {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<V>),
    Obj(Vec<(String, V)>),
}

impl From<&J> for V {
    /// As the game loop spells it (jsonb.rs `text`): a number as `numeric`
    /// prints a JavaScript number, a non-finite one as null.
    fn from(v: &J) -> Self {
        match v {
            J::Null => V::Null,
            J::Bool(b) => V::Bool(*b),
            J::Num(n) if !n.is_finite() => V::Null,
            J::Num(n) => V::Num(numeric(&number(*n))),
            J::Str(s) => V::Str(String::from_utf16_lossy(s)),
            J::Arr(items) => V::Arr(items.iter().map(V::from).collect()),
            J::Obj(fields) => V::Obj(
                fields
                    .iter()
                    .map(|(k, v)| (String::from_utf16_lossy(k), V::from(v)))
                    .collect(),
            ),
        }
    }
}

/// The varlena's payload (what follows its 4-byte header) of `jsonb` `v`.
pub(super) fn jsonb(v: &V) -> Vec<u8> {
    // The buffer starts with the varlena header, so alignment counts it.
    let mut buf = vec![0u8; 4];
    match v {
        V::Arr(_) | V::Obj(_) => {
            value(&mut buf, v);
        }
        // A scalar alone is a one-element array marked as a raw scalar.
        _ => array(&mut buf, std::slice::from_ref(v), true),
    }
    buf.split_off(4)
}

fn pad(buf: &mut Vec<u8>) -> u32 {
    let n = (4 - buf.len() % 4) % 4;
    buf.resize(buf.len() + n, 0);
    n as u32
}

fn put32(buf: &mut [u8], at: usize, v: u32) {
    buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Appends `v`'s data; answers its JEntry (`convertJsonbValue`).
fn value(buf: &mut Vec<u8>, v: &V) -> u32 {
    match v {
        V::Null => JENTRY_ISNULL,
        V::Bool(true) => JENTRY_ISBOOL_TRUE,
        V::Bool(false) => JENTRY_ISBOOL_FALSE,
        V::Num(n) => {
            let padding = pad(buf);
            let num = numeric_varlena(n);
            buf.extend_from_slice(&num);
            JENTRY_ISNUMERIC | (padding + num.len() as u32)
        }
        V::Str(s) => {
            let bytes = s.as_bytes();
            buf.extend_from_slice(bytes);
            bytes.len() as u32
        }
        V::Arr(items) => {
            let base = buf.len();
            array(buf, items, false);
            JENTRY_ISCONTAINER | (buf.len() - base) as u32
        }
        V::Obj(fields) => {
            let base = buf.len();
            object(buf, fields);
            JENTRY_ISCONTAINER | (buf.len() - base) as u32
        }
    }
}

/// `convertJsonbArray`; the padding before it counts as its data.
fn array(buf: &mut Vec<u8>, items: &[V], raw_scalar: bool) {
    pad(buf);
    let mut head = items.len() as u32 | JB_FARRAY;
    if raw_scalar {
        head |= JB_FSCALAR;
    }
    buf.extend_from_slice(&head.to_le_bytes());
    let mut entry = buf.len();
    buf.resize(buf.len() + 4 * items.len(), 0);
    let mut total = 0u32;
    for (i, item) in items.iter().enumerate() {
        let mut meta = value(buf, item);
        total += meta & JENTRY_OFFLENMASK;
        if i % JB_OFFSET_STRIDE == 0 {
            meta = (meta & JENTRY_TYPEMASK) | total | JENTRY_HAS_OFF;
        }
        put32(buf, entry, meta);
        entry += 4;
    }
}

/// `convertJsonbObject`: keys by length then bytes, a repeated key's last
/// value (`uniqueifyJsonbObject`), all the keys' data before the values'.
fn object(buf: &mut Vec<u8>, fields: &[(String, V)]) {
    let mut keyed: Vec<(&[u8], &V)> = vec![];
    for (k, v) in fields {
        let k = k.as_bytes();
        match keyed.iter_mut().find(|(have, _)| *have == k) {
            Some(slot) => slot.1 = v,
            None => keyed.push((k, v)),
        }
    }
    keyed.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.0.cmp(b.0)));
    pad(buf);
    let pairs = keyed.len();
    buf.extend_from_slice(&(pairs as u32 | JB_FOBJECT).to_le_bytes());
    let mut entry = buf.len();
    buf.resize(buf.len() + 8 * pairs, 0);
    let mut total = 0u32;
    for (i, (k, _)) in keyed.iter().enumerate() {
        buf.extend_from_slice(k);
        let mut meta = k.len() as u32;
        total += meta;
        if i % JB_OFFSET_STRIDE == 0 {
            meta = total | JENTRY_HAS_OFF;
        }
        put32(buf, entry, meta);
        entry += 4;
    }
    for (i, (_, v)) in keyed.iter().enumerate() {
        let mut meta = value(buf, v);
        total += meta & JENTRY_OFFLENMASK;
        if (i + pairs).is_multiple_of(JB_OFFSET_STRIDE) {
            meta = (meta & JENTRY_TYPEMASK) | total | JENTRY_HAS_OFF;
        }
        put32(buf, entry, meta);
        entry += 4;
    }
}

/// `numeric_in` then `make_result` of a plain decimal (`-12.5`, `0.0001`):
/// the whole varlena, its 4-byte header first, base-10000 digits with the
/// leading and trailing zero ones dropped, the short header when the
/// weight and scale fit it.
fn numeric_varlena(text: &str) -> Vec<u8> {
    let (negative, t) = match text.strip_prefix('-') {
        Some(t) => (true, t),
        None => (false, text),
    };
    let (int, frac) = t.split_once('.').unwrap_or((t, ""));
    let dscale = frac.len() as i32;
    let int = int.trim_start_matches('0');
    let lead = (4 - int.len() % 4) % 4;
    let tail = (4 - frac.len() % 4) % 4;
    let digits: Vec<u8> = std::iter::repeat_n(b'0', lead)
        .chain(int.bytes())
        .chain(frac.bytes())
        .chain(std::iter::repeat_n(b'0', tail))
        .collect();
    let mut groups: Vec<i16> = digits
        .chunks(4)
        .map(|c| c.iter().fold(0i16, |a, d| a * 10 + i16::from(d - b'0')))
        .collect();
    let mut weight = ((lead + int.len()) / 4) as i32 - 1;
    while groups.first() == Some(&0) {
        groups.remove(0);
        weight -= 1;
    }
    while groups.last() == Some(&0) {
        groups.pop();
    }
    let negative = negative && !groups.is_empty();
    if groups.is_empty() {
        weight = 0;
    }
    let short = dscale <= 0x3F && (-64..=63).contains(&weight);
    let mut out = vec![0u8; 4];
    if short {
        let mut h: u16 = 0x8000 | ((dscale as u16) << 7) | (weight as u16 & 0x3F);
        if negative {
            h |= 0x2000;
        }
        if weight < 0 {
            h |= 0x0040;
        }
        out.extend_from_slice(&h.to_le_bytes());
    } else {
        let sign: u16 = if negative { 0x4000 } else { 0 };
        out.extend_from_slice(&(sign | (dscale as u16 & 0x3FFF)).to_le_bytes());
        out.extend_from_slice(&(weight as i16).to_le_bytes());
    }
    for g in &groups {
        out.extend_from_slice(&g.to_le_bytes());
    }
    let len = out.len() as u32;
    out[..4].copy_from_slice(&(len << 2).to_le_bytes());
    out
}

// ── The row and TOAST ────────────────────────────────────────────────────

/// `TOAST_TUPLE_THRESHOLD` and `TOAST_TUPLE_TARGET` for 8 kB pages.
const TOAST_TUPLE_THRESHOLD: usize = 2032;
/// `MAXALIGN(SizeofHeapTupleHeader)`, with or without a null bitmap for
/// eight columns.
const HOFF: usize = 24;
/// `MAXALIGN(TOAST_POINTER_SIZE)`: a value must exceed it to be toasted.
const TOAST_POINTER_MIN: usize = 24;
/// The size of a toast pointer on disk (1-byte header + varatt_external).
const TOAST_POINTER_SIZE: usize = 18;

#[derive(Clone, Copy, PartialEq)]
enum Form {
    /// Uncompressed, inline.
    Plain,
    /// lz4-compressed, inline: `len` bytes of lz4 after an 8-byte header.
    Compressed(usize),
    /// Out of line; the external size `pg_column_size` reports.
    External(usize),
}

/// One varlena column of the row: its payload's length and its form.
#[derive(Clone)]
struct Varlena<'a> {
    payload: &'a [u8],
    form: Form,
    incompressible: bool,
}

impl Varlena<'_> {
    /// `VARSIZE_ANY` of the in-memory value (`tai_size`).
    fn size(&self) -> usize {
        match self.form {
            Form::Plain => self.payload.len() + 4,
            Form::Compressed(len) => len + 8,
            Form::External(_) => TOAST_POINTER_SIZE,
        }
    }
    /// The bytes it takes in the row, and whether it is aligned to 4.
    fn on_disk(&self) -> (usize, bool) {
        match self.form {
            // `VARATT_CAN_MAKE_SHORT`: a 1-byte header under 127 bytes.
            Form::Plain if self.payload.len() < 127 => (self.payload.len() + 1, false),
            Form::Plain => (self.payload.len() + 4, true),
            Form::Compressed(len) => (len + 8, true),
            Form::External(_) => (TOAST_POINTER_SIZE, false),
        }
    }
    /// `pg_column_size` of the stored value.
    fn column_size(&self) -> usize {
        match self.form {
            Form::External(n) => n,
            _ => self.on_disk().0,
        }
    }
}

fn align(n: usize, to: usize) -> usize {
    n.div_ceil(to) * to
}

/// `heap_compute_data_size` of league_frames: game_id int8, n int4, at
/// timestamptz, kind text, key text, game_time real (nullable), full
/// bool, body jsonb.
fn data_size(kind: &Varlena, key: &Varlena, game_time: bool, body: &Varlena) -> usize {
    let mut n = 8 + 4;
    n = align(n, 8) + 8;
    for v in [kind, key] {
        let (len, aligned) = v.on_disk();
        if aligned {
            n = align(n, 4);
        }
        n += len;
    }
    if game_time {
        n = align(n, 4) + 4;
    }
    n += 1;
    let (len, aligned) = body.on_disk();
    if aligned {
        n = align(n, 4);
    }
    n + len
}

/// `toast_compress_datum` with lz4: the compressed length, when it saves
/// more than two bytes.
fn compress(payload: &[u8]) -> Option<usize> {
    let len = lz4_compressed_len(payload);
    (len <= payload.len() && len + 8 < payload.len().saturating_sub(2)).then_some(len)
}

/// `pg_column_size(body)` of a row whose body's jsonb payload is
/// `payload`, `kind` and `key` that many bytes of UTF-8.
fn stored(payload: &[u8], kind: usize, key: usize, game_time: bool) -> usize {
    let kind_text = vec![0u8; kind];
    let key_text = vec![0u8; key];
    let plain = |p| Varlena {
        payload: p,
        form: Form::Plain,
        incompressible: false,
    };
    // The texts' bytes do not matter but to their own compression, which
    // two short names never pass: they are taken as incompressible.
    let mut cols = [plain(&kind_text), plain(&key_text), plain(payload)];
    cols[0].incompressible = true;
    cols[1].incompressible = true;
    let size = |c: &[Varlena; 3]| data_size(&c[0], &c[1], game_time, &c[2]);
    if HOFF + size(&cols) <= TOAST_TUPLE_THRESHOLD {
        return cols[2].column_size();
    }
    let max = TOAST_TUPLE_THRESHOLD - HOFF;
    // Round 1: compress the largest extended value; one still too large
    // by itself goes out of line.
    while size(&cols) > max {
        let Some(i) = biggest(&cols, true) else { break };
        if cols[i].incompressible {
            break;
        }
        match compress(cols[i].payload) {
            Some(len) => cols[i].form = Form::Compressed(len),
            None => cols[i].incompressible = true,
        }
        if cols[i].size() > max {
            externalize(&mut cols[i]);
        }
    }
    // Round 2: out of line, largest first, until the row fits.
    while size(&cols) > max {
        let Some(i) = biggest(&cols, false) else {
            break;
        };
        externalize(&mut cols[i]);
    }
    cols[2].column_size()
}

/// `toast_tuple_find_biggest_attribute`.
fn biggest(cols: &[Varlena; 3], for_compression: bool) -> Option<usize> {
    let mut best = None;
    let mut best_size = TOAST_POINTER_MIN;
    for (i, c) in cols.iter().enumerate() {
        if matches!(c.form, Form::External(_)) {
            continue;
        }
        if for_compression && (c.incompressible || matches!(c.form, Form::Compressed(_))) {
            continue;
        }
        if c.size() > best_size {
            best = Some(i);
            best_size = c.size();
        }
    }
    best
}

/// `toast_save_datum`'s external size: the value's size less its header.
fn externalize(c: &mut Varlena) {
    c.form = Form::External(c.size() - 4);
}

// ── lz4 ──────────────────────────────────────────────────────────────────

const MINMATCH: usize = 4;
const MFLIMIT: usize = 12;
const LASTLITERALS: usize = 5;
const LZ4_MIN_LENGTH: usize = MFLIMIT + 1;
const LZ4_64K_LIMIT: usize = 65536 + MFLIMIT - 1;
const LZ4_HASHLOG: u32 = 12;
const LZ4_DISTANCE_MAX: usize = 65535;
const SKIP_TRIGGER: u32 = 6;
const RUN_MASK: usize = 15;
const ML_MASK: usize = 15;

fn read32(s: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(s[i..i + 4].try_into().expect("four bytes"))
}

fn read64(s: &[u8], i: usize) -> u64 {
    let mut b = [0u8; 8];
    let end = (i + 8).min(s.len());
    b[..end - i].copy_from_slice(&s[i..end]);
    u64::from_le_bytes(b)
}

/// The length `LZ4_compress_default` writes for `src` (lz4.c
/// `LZ4_compress_generic_validated` without a dictionary, on a 64-bit
/// little-endian machine: a 13-bit table of 16-bit positions below 64 kB,
/// a 12-bit table of 32-bit ones from 5-byte hashes above).
pub(super) fn lz4_compressed_len(src: &[u8]) -> usize {
    let n = src.len();
    let small = n < LZ4_64K_LIMIT;
    let hash = |i: usize| -> usize {
        if small {
            (read32(src, i).wrapping_mul(2_654_435_761) >> (32 - (LZ4_HASHLOG + 1))) as usize
        } else {
            const PRIME5: u64 = 889_523_592_379;
            ((read64(src, i) << 24).wrapping_mul(PRIME5) >> (64 - LZ4_HASHLOG)) as usize
        }
    };
    let mut table = vec![
        0usize;
        if small {
            1 << (LZ4_HASHLOG + 1)
        } else {
            1 << LZ4_HASHLOG
        }
    ];
    let literals = |len: usize| {
        1 + if len >= RUN_MASK {
            (len - RUN_MASK) / 255 + 1
        } else {
            0
        } + len
    };
    let mut out = 0usize;
    let mut anchor = 0usize;
    'compress: {
        if n < LZ4_MIN_LENGTH {
            break 'compress;
        }
        let mflimit_plus_one = n - MFLIMIT + 1;
        let matchlimit = n - LASTLITERALS;
        let far = |m: usize, cur: usize| !small && m + LZ4_DISTANCE_MAX < cur;
        table[hash(0)] = 0;
        let mut ip = 1usize;
        let mut forward_h = hash(ip);
        loop {
            // Find a match.
            let mut m;
            {
                let mut forward = ip;
                let mut step = 1usize;
                let mut search = 1usize << SKIP_TRIGGER;
                loop {
                    let h = forward_h;
                    let current = forward;
                    m = table[h];
                    ip = forward;
                    forward += step;
                    step = search >> SKIP_TRIGGER;
                    search += 1;
                    if forward > mflimit_plus_one {
                        break 'compress;
                    }
                    forward_h = hash(forward);
                    table[h] = current;
                    if far(m, current) {
                        continue;
                    }
                    if read32(src, m) == read32(src, ip) {
                        break;
                    }
                }
            }
            // Catch up.
            while ip > anchor && m > 0 && src[ip - 1] == src[m - 1] {
                ip -= 1;
                m -= 1;
            }
            // The literals and their token.
            let lit = ip - anchor;
            out +=
                1 + if lit >= RUN_MASK {
                    (lit - RUN_MASK) / 255 + 1
                } else {
                    0
                } + lit;
            loop {
                // The offset, then the match's length.
                out += 2;
                let mut a = ip + MINMATCH;
                let mut b = m + MINMATCH;
                while a < matchlimit && src[a] == src[b] {
                    a += 1;
                    b += 1;
                }
                let code = a - (ip + MINMATCH);
                ip = a;
                if code >= ML_MASK {
                    out += (code - ML_MASK) / 255 + 1;
                }
                anchor = ip;
                if ip >= mflimit_plus_one {
                    break 'compress;
                }
                // Fill the table.
                table[hash(ip - 2)] = ip - 2;
                // Test the next position.
                let h = hash(ip);
                let current = ip;
                m = table[h];
                table[h] = current;
                if !far(m, current) && read32(src, m) == read32(src, ip) {
                    // A match with no literals before it.
                    out += 1;
                    continue;
                }
                break;
            }
            ip += 1;
            forward_h = hash(ip);
        }
    }
    out + literals(n - anchor)
}

#[cfg(test)]
mod tests {
    use super::super::s16;
    use super::*;
    use crate::service::web::reports::parse;

    const BANNABLE: &str = "[35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 350, 360, 48, 711, 50, 51, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 412, 67, 68, 69, 72, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 777, 85, 86, 420, 89, 90, 91, 92, 421, 427, 429, 96, 432, 98, 99, 101, 102, 103, 104, 105, 106, 799, 800, 107, 110, 111, 804, 805, 112, 113, 114, 115, 117, 119, 120, 121, 122, 126, 127, 131, 133, 134, 136, 141, 142, 143, 145, 147, 150, 497, 498, 154, 157, 161, 163, 164, 166, 516, 517, 518, 523, 526, 875, 876, 887, 888, 200, 893, 201, 895, 202, 897, 203, 555, 901, 902, 904, 910, 221, 222, 223, 233, 234, 235, 236, 238, 240, 245, 246, 254, 950, 266, 267, 268, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, -1]";

    fn body_of(text: &str) -> J {
        parse(text).expect("json")
    }

    /// `pg_column_size(x::jsonb)` of a value not stored: its whole varlena.
    #[test]
    fn the_binary_form_has_postgres_s_length() {
        // Read from PostgreSQL 19 with `SELECT pg_column_size('<text>'::jsonb)`.
        for (text, size) in [
            ("{}", 8),
            ("[]", 8),
            ("1", 20),
            ("\"ab\"", 14),
            ("{\"a\": 1}", 28),
            ("{\"a\": 1, \"bb\": [true, null, \"x\"]}", 53),
            ("[1.5, -0.0001, 12345678901234567890, 0]", 66),
        ] {
            assert_eq!(jsonb(&V::from(&body_of(text))).len() + 4, size, "{text}");
        }
    }

    #[test]
    fn small_inputs_stay_literals() {
        assert_eq!(lz4_compressed_len(b""), 1);
        assert_eq!(lz4_compressed_len(b"abc"), 4);
        // Twenty identical bytes: a token and a literal, an offset and a
        // match to the last five, which go as literals with their token.
        assert_eq!(lz4_compressed_len(&[7u8; 20]), 10);
    }

    #[test]
    fn a_small_frame_keeps_its_short_header() {
        let row = body_of(
            r#"{"n": 1, "at": "2026-12-17T21:00:00+00:00", "key": "/x", "body": {"a": 1}, "full": true, "kind": "lcu", "game_id": 7, "game_time": null}"#,
        );
        assert_eq!(frame_body_size(&row), Some(25.0));
        let none = body_of(r#"{"kind": "lcu", "key": "/x", "body": null}"#);
        assert_eq!(frame_body_size(&none), None);
    }

    /// A frame Postgres held on 2026-12-19, with the size it reported:
    /// the row passes 2032 bytes, so its body went through lz4.
    #[test]
    fn a_large_frame_is_compressed_as_postgres_did() {
        let row = J::Obj(vec![
            (s16("kind"), J::Str(s16("lcu"))),
            (
                s16("key"),
                J::Str(s16("/lol-champ-select/v1/bannable-champion-ids")),
            ),
            (s16("game_time"), J::Null),
            (s16("body"), body_of(BANNABLE)),
        ]);
        assert_eq!(frame_body_size(&row), Some(758.0));
    }

    /// A body lz4 cannot shrink and too large for the row goes out of line
    /// as it is: its size is its payload.
    #[test]
    fn an_incompressible_body_is_stored_out_of_line() {
        let mut x: u32 = 1;
        let text: String = (0..3000)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                char::from(b'!' + ((x >> 16) % 90) as u8)
            })
            .collect();
        let payload = jsonb(&V::Str(text));
        assert!(lz4_compressed_len(&payload) + 8 >= payload.len() - 2);
        assert_eq!(stored(&payload, 4, 26, true), payload.len());
    }
}
