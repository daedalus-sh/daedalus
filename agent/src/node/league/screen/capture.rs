//! One frame of the League game window through Windows.Graphics.Capture,
//! as a JPEG at the window's own size (mod.rs says why this API).
//!
//! Each picture is its own short capture session: a Direct3D 11 device,
//! a free-threaded frame pool of one buffer, the session started without
//! the yellow border (Windows 11 honours that; Windows 10 draws it for the
//! moment the session lives) and without the cursor, the first frame
//! copied to a CPU-readable texture, everything closed again. Five seconds
//! apart, that costs less than keeping a session open that the GPU fills at
//! the game's frame rate.

use anyhow::{anyhow, bail, Context, Result};

use super::Shot;
use windows::core::{factory, w, Interface};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic};

/// JPEG quality, and the lower one tried when a picture comes out past
/// what its parts can carry.
const QUALITY: u8 = 80;
const QUALITY_SMALLER: u8 = 60;
/// How long to wait for the first frame of a session.
const FIRST_FRAME: std::time::Duration = std::time::Duration::from_millis(1500);

/// A picture of the game's window; None while no game runs, or while its
/// window is minimised.
pub fn game_window(wanted: &dyn Fn(&str) -> bool) -> Result<Option<Shot>> {
    let Some((hwnd, window)) = find(wanted) else {
        return Ok(None);
    };
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return Ok(None);
    }
    // Once per thread; a second call answers that it was done already.
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let (width, height, bgra) = frame(hwnd)?;
    let mut jpeg = encode(&bgra, width, height, QUALITY)?;
    let carried =
        crate::link::wire::MAX_SCREEN_DATA * crate::link::wire::MAX_SCREEN_PARTS as usize / 4 * 3;
    if jpeg.len() > carried {
        jpeg = encode(&bgra, width, height, QUALITY_SMALLER)?;
    }
    Ok(Some(Shot {
        width,
        height,
        window,
        jpeg,
    }))
}

/// A wanted window and whose it is: League's by its title, then by its
/// class; an integration's by the title it names.
fn find(wanted: &dyn Fn(&str) -> bool) -> Option<(HWND, &'static str)> {
    let found = |h: windows::core::Result<HWND>| h.ok().filter(|h| !h.is_invalid());
    let league = || unsafe {
        found(FindWindowW(None, w!("League of Legends (TM) Client")))
            .or_else(|| found(FindWindowW(w!("RiotWindowClass"), None)))
    };
    if wanted("game") {
        if let Some(h) = league() {
            return Some((h, "game"));
        }
    }
    crate::integrations::ALL
        .iter()
        .filter(|i| wanted(i.id))
        .find_map(|i| {
            let title = windows::core::HSTRING::from(i.reader.window.as_ref()?.title);
            found(unsafe { FindWindowW(None, &title) }).map(|h| (h, i.id))
        })
}

/// One frame of `hwnd`: its size and its pixels, BGRA, rows packed.
fn frame(hwnd: HWND) -> Result<(u32, u32, Vec<u8>)> {
    let (device, context) = d3d()?;
    let dxgi: IDXGIDevice = device.cast()?;
    let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi)? }.cast()?;

    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem =
        unsafe { interop.CreateForWindow(hwnd) }.context("the window cannot be captured")?;
    let size = item.Size()?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &winrt,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        1,
        size,
    )?;
    let session = pool.CreateCaptureSession(&item)?;
    // Both are newer than the API itself; where they are missing the
    // picture is taken all the same.
    let _ = session.SetIsBorderRequired(false);
    let _ = session.SetIsCursorCaptureEnabled(false);
    session.StartCapture()?;

    let until = std::time::Instant::now() + FIRST_FRAME;
    let got = loop {
        if let Ok(f) = pool.TryGetNextFrame() {
            break Some(f);
        }
        if std::time::Instant::now() >= until {
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let result = match got {
        Some(f) => {
            let content = f.ContentSize()?;
            let surface = f.Surface()?;
            let access: IDirect3DDxgiInterfaceAccess = surface.cast()?;
            let texture: ID3D11Texture2D = unsafe { access.GetInterface()? };
            let pixels = read(&device, &context, &texture, content.Width, content.Height);
            let _ = f.Close();
            pixels
        }
        None => Err(anyhow!("no frame within {FIRST_FRAME:?}")),
    };
    let _ = session.Close();
    let _ = pool.Close();
    result
}

fn d3d() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let mut device = None;
    let mut context = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    match (device, context) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => bail!("no Direct3D 11 device"),
    }
}

/// `texture`'s pixels, through a staging copy the CPU may read; at most
/// `want_w` × `want_h` of it (the window may be smaller than its buffer).
fn read(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
    want_w: i32,
    want_h: i32,
) -> Result<(u32, u32, Vec<u8>)> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { texture.GetDesc(&mut desc) };
    let width = (want_w.max(1) as u32).min(desc.Width);
    let height = (want_h.max(1) as u32).min(desc.Height);
    desc.Usage = D3D11_USAGE_STAGING;
    desc.BindFlags = 0;
    desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
    desc.MiscFlags = 0;
    let mut staging = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut staging))? };
    let staging = staging.ok_or_else(|| anyhow!("no staging texture"))?;
    unsafe { context.CopyResource(&staging, texture) };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))? };
    let row = width as usize * 4;
    let pitch = mapped.RowPitch as usize;
    let mut out = Vec::with_capacity(row * height as usize);
    // SAFETY: the mapping holds `pitch` bytes for each of the texture's
    // rows, and `height` is at most their number, `row` at most `pitch`.
    unsafe {
        let base = mapped.pData as *const u8;
        for y in 0..height as usize {
            out.extend_from_slice(std::slice::from_raw_parts(base.add(y * pitch), row));
        }
        context.Unmap(&staging, 0);
    }
    Ok((width, height, out))
}

fn encode(bgra: &[u8], width: u32, height: u32, quality: u8) -> Result<Vec<u8>> {
    let w = u16::try_from(width).context("a picture too wide for JPEG")?;
    let h = u16::try_from(height).context("a picture too tall for JPEG")?;
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality)
        .encode(bgra, w, h, jpeg_encoder::ColorType::Bgra)
        .context("JPEG")?;
    Ok(out)
}
