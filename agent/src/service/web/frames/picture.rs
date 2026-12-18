//! The game pictures the MCP tools send: core/league/picture.ts (`regionOf`,
//! `cut`), core/aoe/assist.ts's `CUTS`, and the `reply(data, shot)` of
//! host/mcp/league.ts and aoe.ts. Which machine's picture, and when, is the
//! tools' to choose.
//!
//! A picture is the newest one a machine pushed (frames.rs keeps it in
//! memory, as core/league/screen.ts does): decoded once, kept decoded while
//! it is the newest, and cut from there. The JPEG sent back is this crate's
//! encoder's at the app's quality and sampling; its bytes are not jpeg-js's.
#![expect(
    dead_code,
    reason = "6.9.2: league.screen, aoe.screen and the picture argument call it next (stream K)"
)]
use super::super::mcp::{Content, Outcome};
use super::super::operations::OpError;
use super::super::reports::{date_parse, number, stringify, J};
use super::Screen;
use base64::Engine;
use std::sync::{Arc, Mutex};

/// A rectangle in fractions of the window: left, top, right, bottom.
pub(in crate::service::web) type Region = [f64; 4];

/// The widest a picture is sent; wider ones are scaled down by a whole factor.
const MAX_WIDTH: usize = 1720;
const QUALITY: u8 = 82;
/// jpeg-js's `maxResolutionInMP`: a bigger picture is refused.
const MAX_PIXELS: usize = 40_000_000;

/// A cut picture, as `cut` returns it: its size and the JPEG as base64.
#[derive(Clone, Debug)]
pub(in crate::service::web) struct Picture {
    pub(in crate::service::web) width: usize,
    pub(in crate::service::web) height: usize,
    pub(in crate::service::web) data: String,
}

/// `screen()`'s answer: the picture, how old it is, the window's size and
/// the view it shows.
#[derive(Clone, Debug)]
pub(in crate::service::web) struct Shot {
    pub(in crate::service::web) picture: Picture,
    pub(in crate::service::web) age_secs: f64,
    pub(in crate::service::web) window: String,
    pub(in crate::service::web) view: String,
}

/// Decoded RGB, three bytes a pixel.
struct Pixels {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

/// The newest decoded picture, by its `at` (picture.ts `pixels`).
fn kept() -> &'static Mutex<Option<(String, Arc<Pixels>)>> {
    static KEPT: Mutex<Option<(String, Arc<Pixels>)>> = Mutex::new(None);
    &KEPT
}

fn decode(jpeg: &[u8]) -> Result<Pixels, OpError> {
    let mut d = jpeg_decoder::Decoder::new(jpeg);
    d.read_info().map_err(|_| OpError::Failed)?;
    let info = d.info().ok_or(OpError::Failed)?;
    let (width, height) = (usize::from(info.width), usize::from(info.height));
    if width * height > MAX_PIXELS {
        return Err(OpError::Failed);
    }
    let raw = d.decode().map_err(|_| OpError::Failed)?;
    let rgb = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => raw,
        jpeg_decoder::PixelFormat::L8 => raw.iter().flat_map(|&l| [l, l, l]).collect(),
        jpeg_decoder::PixelFormat::L16 => raw
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0]])
            .collect(),
        jpeg_decoder::PixelFormat::CMYK32 => raw
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let k = u16::from(p[3]);
                p[..3].iter().map(move |&c| (u16::from(c) * k / 255) as u8)
            })
            .collect(),
    };
    if rgb.len() != width * height * 3 {
        return Err(OpError::Failed);
    }
    Ok(Pixels { width, height, rgb })
}

fn pixels(s: &Screen) -> Result<Arc<Pixels>, OpError> {
    if let Ok(k) = kept().lock() {
        if let Some((at, px)) = k.as_ref() {
            if *at == s.at {
                return Ok(px.clone());
            }
        }
    }
    let jpeg = base64::engine::general_purpose::STANDARD
        .decode(s.data.as_bytes())
        .map_err(|_| OpError::Failed)?;
    let px = Arc::new(decode(&jpeg)?);
    if let Ok(mut k) = kept().lock() {
        *k = Some((s.at.clone(), px.clone()));
    }
    Ok(px)
}

/// picture.ts `regionOf`: where a named view of League's default HUD is.
/// `view` is minimap, hud or anything else (scores).
pub(in crate::service::web) fn region_of(
    view: &str,
    w: f64,
    h: f64,
    minimap_scale: Option<f64>,
    flipped: bool,
) -> Region {
    if view == "minimap" {
        let side = (0.17 * minimap_scale.unwrap_or(1.0) + 0.05).clamp(0.2, 0.6) * h;
        let fx = side / w;
        return if flipped {
            [0.0, 1.0 - side / h, fx, 1.0]
        } else {
            [1.0 - fx, 1.0 - side / h, 1.0, 1.0]
        };
    }
    if view == "hud" {
        let half = w.min(h * 1.15) / w / 2.0;
        return [0.5 - half, 0.78, 0.5 + half, 1.0];
    }
    let fx = w.min(h * 0.75) / w;
    [1.0 - fx, 0.0, 1.0, 0.32]
}

/// core/aoe/assist.ts `CUTS`: the minimap and the resource bar of the
/// game's default interface; none for `full`.
pub(in crate::service::web) fn aoe_cut(view: &str, w: f64, h: f64) -> Option<Region> {
    match view {
        "minimap" => {
            let side = 0.24 * h;
            Some([1.0 - side / w, 1.0 - side / h, 1.0, 1.0])
        }
        "resources" => Some([0.0, 0.0, (0.8 * h / w).min(1.0), 0.06]),
        _ => None,
    }
}

/// picture.ts `cut`: `region` of the picture as a JPEG, scaled down by a
/// whole factor (a box filter) when wider than `MAX_WIDTH`.
fn cut_pixels(px: &Pixels, region: Option<Region>) -> Result<Picture, OpError> {
    let clamp = |v: f64| v.clamp(0.0, 1.0);
    let [l, t, r, b] = region.unwrap_or([0.0, 0.0, 1.0, 1.0]).map(clamp);
    let (pw, ph) = (px.width as f64, px.height as f64);
    let x0 = (l.min(r) * pw).floor() as usize;
    let y0 = (t.min(b) * ph).floor() as usize;
    let sw = ((r - l).abs() * pw).floor().max(1.0) as usize;
    let sh = ((b - t).abs() * ph).floor().max(1.0) as usize;
    let f = sw.div_ceil(MAX_WIDTH).max(1);
    let width = (sw / f).max(1);
    let height = (sh / f).max(1);
    let n = (f * f) as u32;
    let mut out = vec![0u8; width * height * 3];
    for y in 0..height {
        for x in 0..width {
            let (mut rr, mut gg, mut bb) = (0u32, 0u32, 0u32);
            for dy in 0..f {
                let row = y0 + y * f + dy;
                for dx in 0..f {
                    let col = x0 + x * f + dx;
                    if row < px.height && col < px.width {
                        let i = (row * px.width + col) * 3;
                        rr += u32::from(px.rgb[i]);
                        gg += u32::from(px.rgb[i + 1]);
                        bb += u32::from(px.rgb[i + 2]);
                    }
                }
            }
            let o = (y * width + x) * 3;
            // A Uint8Array keeps the integer part of `sum / n`.
            out[o] = (rr / n) as u8;
            out[o + 1] = (gg / n) as u8;
            out[o + 2] = (bb / n) as u8;
        }
    }
    let (w16, h16) = (
        u16::try_from(width).map_err(|_| OpError::Failed)?,
        u16::try_from(height).map_err(|_| OpError::Failed)?,
    );
    let mut jpeg = vec![];
    let mut enc = jpeg_encoder::Encoder::new(&mut jpeg, QUALITY);
    // jpeg-js samples every channel at full resolution.
    enc.set_sampling_factor(jpeg_encoder::SamplingFactor::F_1_1);
    enc.encode(&out, w16, h16, jpeg_encoder::ColorType::Rgb)
        .map_err(|_| OpError::Failed)?;
    Ok(Picture {
        width,
        height,
        data: base64::engine::general_purpose::STANDARD.encode(&jpeg),
    })
}

/// `cut(s, region)`, off the async threads: decoding a wide picture takes
/// tens of milliseconds.
async fn cut(s: Screen, region: Option<Region>) -> Result<Picture, OpError> {
    tokio::task::spawn_blocking(move || cut_pixels(&*pixels(&s)?, region))
        .await
        .map_err(|_| OpError::Failed)?
}

/// `Math.round(x)`.
fn round(x: f64) -> f64 {
    (x + 0.5).floor()
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_millis() as f64)
}

/// The shot of `s` cut to `region`, with its age, size and view.
pub(in crate::service::web) async fn shot(
    s: &Screen,
    region: Option<Region>,
    view: &str,
    asked: bool,
) -> Result<Shot, OpError> {
    let age = date_parse(&s.at).map_or(f64::NAN, |at| round((now_ms() - at) / 1000.0));
    let window = format!("{}x{}", number(s.width), number(s.height));
    let picture = cut(s.clone(), region).await?;
    Ok(Shot {
        picture,
        age_secs: age,
        window,
        view: if asked { "region".into() } else { view.into() },
    })
}

/// `reply(data, shot)` of host/mcp/league.ts and aoe.ts: compact JSON, and
/// with a picture, `picture: { ageSecs, window, view, sent }` set on the
/// data and the image after the text.
pub(in crate::service::web) fn reply(data: &J, shot: Option<&Shot>) -> Outcome {
    let Some(shot) = shot else {
        return Outcome {
            content: vec![Content::Text(stringify(Some(data)))],
            error: false,
        };
    };
    let key = |k: &str| -> Vec<u16> { k.encode_utf16().collect() };
    let text = |t: &str| J::Str(t.encode_utf16().collect());
    let about = J::Obj(vec![
        (key("ageSecs"), J::Num(shot.age_secs)),
        (key("window"), text(&shot.window)),
        (key("view"), text(&shot.view)),
        (
            key("sent"),
            text(&format!("{}x{}", shot.picture.width, shot.picture.height)),
        ),
    ]);
    // `{ ...data, picture }`: a `picture` the data holds keeps its place.
    let mut fields = match data {
        J::Obj(f) => f.clone(),
        _ => vec![],
    };
    match fields.iter_mut().find(|(k, _)| *k == key("picture")) {
        Some(slot) => slot.1 = about,
        None => fields.push((key("picture"), about)),
    }
    Outcome {
        content: vec![
            Content::Text(stringify(Some(&J::Obj(fields)))),
            Content::Image {
                data: shot.picture.data.clone(),
                mime_type: "image/jpeg".into(),
            },
        ],
        error: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::web::reports::parse;

    /// A view, the window's size, the HUD's minimap scale and flip, and the
    /// region Node computes; `aoe:` views are AoE's `CUTS`.
    type Case = (&'static str, f64, f64, Option<f64>, bool, Region);

    /// `regionOf` and `CUTS` as Node computes them (recorded in node 24).
    /// The `.in` file is `rec.mjs`'s output; regenerate with the same formulas.
    #[test]
    fn regions_are_the_apps() {
        let cases: &[Case] = include!("picture-regions.in");
        for (view, w, h, scale, flipped, want) in cases {
            let got = if let Some(v) = view.strip_prefix("aoe:") {
                aoe_cut(v, *w, *h).unwrap()
            } else {
                region_of(view, *w, *h, *scale, *flipped)
            };
            assert_eq!(got, *want, "{view} {w}x{h} {scale:?} {flipped}");
        }
    }

    fn gradient(w: usize, h: usize) -> Pixels {
        let mut rgb = Vec::with_capacity(w * h * 3);
        for y in 0..h {
            for x in 0..w {
                rgb.extend([(x % 256) as u8, (y % 256) as u8, 128]);
            }
        }
        Pixels {
            width: w,
            height: h,
            rgb,
        }
    }

    #[test]
    fn a_cut_is_the_region_at_its_size() {
        let px = gradient(64, 32);
        let p = cut_pixels(&px, Some([0.5, 0.5, 1.0, 1.0])).unwrap();
        assert_eq!((p.width, p.height), (32, 16));
        let back = decode(
            &base64::engine::general_purpose::STANDARD
                .decode(&p.data)
                .unwrap(),
        )
        .unwrap();
        assert_eq!((back.width, back.height), (32, 16));
        // The top-left pixel of the cut is the source's (32, 16), give or
        // take the codec.
        let d = |a: u8, b: u8| (i16::from(a) - i16::from(b)).abs();
        assert!(
            d(back.rgb[0], 32) <= 6 && d(back.rgb[1], 16) <= 6,
            "{:?}",
            &back.rgb[..3]
        );
        let whole = cut_pixels(&px, None).unwrap();
        assert_eq!((whole.width, whole.height), (64, 32));
        // A reversed region is the same rectangle; an empty one is a pixel.
        let rev = cut_pixels(&px, Some([1.0, 1.0, 0.5, 0.5])).unwrap();
        assert_eq!((rev.width, rev.height), (32, 16));
        let dot = cut_pixels(&px, Some([0.3, 0.3, 0.3, 0.3])).unwrap();
        assert_eq!((dot.width, dot.height), (1, 1));
    }

    #[test]
    fn a_wide_picture_is_scaled_by_a_whole_factor() {
        let px = gradient(3440, 8);
        let p = cut_pixels(&px, None).unwrap();
        // ceil(3440 / 1720) = 2.
        assert_eq!((p.width, p.height), (1720, 4));
        let px = gradient(3441, 9);
        let p = cut_pixels(&px, None).unwrap();
        assert_eq!((p.width, p.height), (1147, 3));
    }

    #[test]
    fn a_reply_carries_the_picture_after_its_text() {
        let shot = Shot {
            picture: Picture {
                width: 4,
                height: 2,
                data: "AAAA".into(),
            },
            age_secs: 3.0,
            window: "1920x1080".into(),
            view: "minimap".into(),
        };
        let data = parse(r#"{"state":"in game","picture":1,"x":2}"#).unwrap();
        let out = reply(&data, Some(&shot));
        let [Content::Text(t), Content::Image {
            data: img,
            mime_type,
        }] = out.content.as_slice()
        else {
            panic!()
        };
        assert_eq!(
            t,
            r#"{"state":"in game","picture":{"ageSecs":3,"window":"1920x1080","view":"minimap","sent":"4x2"},"x":2}"#
        );
        assert_eq!((img.as_str(), mime_type.as_str()), ("AAAA", "image/jpeg"));
        let empty = reply(&J::Obj(vec![]), Some(&shot));
        let Content::Text(t) = &empty.content[0] else {
            panic!()
        };
        assert_eq!(
            t,
            r#"{"picture":{"ageSecs":3,"window":"1920x1080","view":"minimap","sent":"4x2"}}"#
        );
        let none = reply(&data, None);
        assert_eq!(none.content.len(), 1);
    }
}
